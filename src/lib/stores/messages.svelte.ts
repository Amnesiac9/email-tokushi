import { api, isErrorKind, type MessageBody, type MessageQuery, type MessageSort, type MessageSummary } from '$lib/api';
import { settingsStore } from '$lib/stores/settings.svelte';
import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';

const PAGE = 50;

/** List filters (session only; the sort order is saved in settings). */
export interface ListFilter {
  unreadOnly:  boolean;
  flaggedOnly: boolean;
}

/** What the visible list was loaded for; replaced whenever any part changes. */
interface ListContext {
  accountId: string;
  folderId:  string;
  query:     MessageQuery;
}

/** Put `msg` back at `index` (clamped), unless it's already there. */
function reinsert(list: MessageSummary[], msg: MessageSummary, index: number): MessageSummary[] {
  if (list.some(m => m.id === msg.id)) return list;
  const at = Math.max(0, Math.min(index, list.length));
  return [...list.slice(0, at), msg, ...list.slice(at)];
}

/**
 * The message list for the open folder.  Lists come from the local cache;
 * background sync keeps the cache current and announces changes (see
 * `refresh`), so opening a folder never waits on the network.
 */
class MessageStore {
  messages       = $state<MessageSummary[]>([]);
  selectedId     = $state<number | null>(null);
  selectedBody   = $state<MessageBody | null>(null);
  selectedImages = $state<Record<string, string>>({});
  loading        = $state(false);
  loadingMore    = $state(false);
  hasMore        = $state(true);
  bodyLoading    = $state(false);
  bodyError      = $state<string | null>(null);
  actionError    = $state<string | null>(null);
  filter         = $state<ListFilter>({ unreadOnly: false, flaggedOnly: false });

  private context: ListContext | null = null;
  private markReadTimer: ReturnType<typeof setTimeout> | null = null;
  /**
   * Ids deleted this session.  Hidden from every list read so a refresh that
   * races the server move can't bring them back (ids are never reused).
   */
  private deleted = new Set<number>();
  /** Rows read from the cache so far (the offset for the next page). */
  private loadedRows = 0;

  selectedMessage = $derived(this.messages.find(m => m.id === this.selectedId));

  get sort(): MessageSort {
    return settingsStore.general.listSort;
  }

  get filterActive(): boolean {
    return this.filter.unreadOnly || this.filter.flaggedOnly;
  }

  private currentQuery(): MessageQuery {
    return {
      sort:         this.sort,
      unread_only:  this.filter.unreadOnly,
      flagged_only: this.filter.flaggedOnly,
    };
  }

  private isActive(accountId: string, folderId: string): boolean {
    return this.context?.accountId === accountId && this.context.folderId === folderId;
  }

  private visible(list: MessageSummary[]): MessageSummary[] {
    return list.filter(m => !this.deleted.has(m.id));
  }

  /** Show a folder from the cache and ask sync to refresh it now. */
  async load(accountId: string, folderId: string) {
    this.context = { accountId, folderId, query: this.currentQuery() };
    await this.readFirstPage();
    // New mail, deletions and flag changes arrive via `refresh`.
    api.syncNow(accountId, folderId).catch(e => console.error('sync request failed:', e));
  }

  setSort(sort: MessageSort) {
    if (sort === this.sort) return;
    settingsStore.setGeneral({ listSort: sort });
    this.requery();
  }

  setFilter(patch: Partial<ListFilter>) {
    Object.assign(this.filter, patch);
    this.requery();
  }

  /** Re-read the open folder after the sort or filter changed. */
  private requery() {
    if (!this.context) return;
    this.context = { ...this.context, query: this.currentQuery() };
    this.readFirstPage();
  }

  private async readFirstPage() {
    const ctx = this.context;
    if (!ctx) return;
    if (this.messages.length === 0) this.loading = true;
    try {
      const list = await api.listMessages(ctx.accountId, ctx.folderId, ctx.query, 0, PAGE);
      if (this.context !== ctx) return;
      messageFlagsStore.syncFromServer(list);
      this.messages = this.visible(list);
      this.loadedRows = list.length;
      this.hasMore = list.length >= PAGE;
    } catch (e) {
      console.error('Failed to load messages:', e);
    } finally {
      if (this.context === ctx) this.loading = false;
    }
  }

  async loadMore() {
    const ctx = this.context;
    if (!ctx || this.loadingMore || this.loading || !this.hasMore) return;
    this.loadingMore = true;
    try {
      const more = await api.listMessages(ctx.accountId, ctx.folderId, ctx.query, this.loadedRows, PAGE);
      if (this.context !== ctx) return;
      messageFlagsStore.syncFromServer(more);
      const known = new Set(this.messages.map(m => m.id));
      this.messages = [...this.messages, ...this.visible(more).filter(m => !known.has(m.id))];
      this.loadedRows += more.length;
      this.hasMore = more.length >= PAGE;
    } catch (e) {
      console.error('Failed to load more messages:', e);
      this.hasMore = false; // don't retry in a loop; the next refresh resets it
    } finally {
      this.loadingMore = false;
    }
  }

  /**
   * Re-read the visible list from the cache after sync changed the folder,
   * keeping the loaded depth.  The open message stays visible even if it
   * vanished on the server, so it isn't yanked away mid-read.
   */
  async refresh(accountId: string, folderId: string) {
    const ctx = this.context;
    if (!ctx || !this.isActive(accountId, folderId)) return;
    const limit = Math.max(PAGE, this.loadedRows);
    try {
      const rows = await api.listMessages(accountId, folderId, ctx.query, 0, limit);
      if (this.context !== ctx) return;
      messageFlagsStore.syncFromServer(rows);
      let list = this.visible(rows);
      // Keep the open message where it was (e.g. it was just read while
      // "Unread" is filtered, or it vanished on the server mid-read).
      const sel = this.selectedId;
      const index = this.messages.findIndex(m => m.id === sel);
      if (sel !== null && this.selectedBody !== null && index !== -1 && !this.deleted.has(sel)) {
        list = reinsert(list, this.messages[index], index);
      }
      this.messages = list;
      this.loadedRows = rows.length;
      this.hasMore = rows.length >= limit;
      this.loading = false;
    } catch (e) {
      console.error('Failed to refresh messages:', e);
    }
  }

  async select(id: number) {
    if (this.markReadTimer) { clearTimeout(this.markReadTimer); this.markReadTimer = null; }

    this.selectedId     = id;
    this.selectedBody   = null;
    this.selectedImages = {};
    this.bodyError      = null;
    this.bodyLoading    = true;

    // Mark as read per settings (0 = instantly, >0 = delay in seconds, -1 = never)
    const delay = settingsStore.general.markReadAfter;
    if (delay === 0) {
      this.markRead(id);
    } else if (delay > 0) {
      this.markReadTimer = setTimeout(() => {
        this.markReadTimer = null;
        if (this.selectedId === id) this.markRead(id);
      }, delay * 1000);
    }

    try {
      const body = await api.getMessageBody(id);
      if (this.selectedId !== id) return;
      this.selectedBody = body;
    } catch (e) {
      if (this.selectedId !== id) return;
      if (isErrorKind(e, 'not_found')) {
        this.deleted.add(id);
        this.messages = this.messages.filter(m => m.id !== id);
        this.selectedId = null;
      } else {
        this.bodyError = String(e instanceof Error ? e.message : e);
      }
      return;
    } finally {
      if (this.selectedId === id) this.bodyLoading = false;
    }

    // Inline images are cached with the body; load them after the text shows.
    api.getMessageImages(id)
      .then(images => { if (this.selectedId === id) this.selectedImages = images; })
      .catch(() => { /* images just won't substitute */ });
  }

  /** Mark read locally and on the server (no-op if already read). */
  private markRead(id: number) {
    const msg = this.messages.find(m => m.id === id);
    if (!msg || msg.is_read) return;
    msg.is_read = true;
    api.setMessageRead(id, true).catch(e => console.error('Failed to mark message as read:', e));
  }

  setRead(id: number, read: boolean) {
    const msg = this.messages.find(m => m.id === id);
    if (msg) msg.is_read = read;
    api.setMessageRead(id, read).catch(e => console.error('Failed to update read state:', e));
  }

  /**
   * Delete (move to Trash).  Removed from the list immediately and the next
   * message is opened; restored if the server refuses.
   */
  async remove(id: number) {
    const index = this.messages.findIndex(m => m.id === id);
    if (index === -1) return;
    const removed = this.messages[index];
    const wasSelected = this.selectedId === id;

    this.deleted.add(id);
    this.messages = this.messages.filter(m => m.id !== id);
    if (wasSelected) {
      const next = this.messages[index] ?? this.messages[index - 1];
      if (next) this.select(next.id);
      else this.clearSelection();
    }

    try {
      await api.deleteMessage(id);
      this.actionError = null;
    } catch (e) {
      console.error('Delete failed:', e);
      this.actionError = `Couldn't delete "${removed.subject || '(no subject)'}": ${e instanceof Error ? e.message : e}`;
      this.deleted.delete(id);
      this.messages = reinsert(this.messages, removed, index);
    }
  }

  clearSelection() {
    if (this.markReadTimer) { clearTimeout(this.markReadTimer); this.markReadTimer = null; }
    this.selectedId     = null;
    this.selectedBody   = null;
    this.selectedImages = {};
    this.bodyError      = null;
  }

  clear() {
    this.clearSelection();
    this.messages    = [];
    this.loadedRows  = 0;
    this.hasMore     = true;
    this.loadingMore = false;
    this.context     = null;
  }
}

export const messageStore = new MessageStore();

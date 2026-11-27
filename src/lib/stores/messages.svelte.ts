import { api, isErrorKind, type MessageBody, type MessageSummary } from '$lib/api';
import { settingsStore } from '$lib/stores/settings.svelte';
import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';

const PAGE = 50;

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

  /** Account and folder the list belongs to. */
  private context: { accountId: string; folderId: string } | null = null;
  private markReadTimer: ReturnType<typeof setTimeout> | null = null;

  selectedMessage = $derived(this.messages.find(m => m.id === this.selectedId));

  private isActive(accountId: string, folderId: string): boolean {
    return this.context?.accountId === accountId && this.context.folderId === folderId;
  }

  /** Show a folder from the cache and ask sync to refresh it now. */
  async load(accountId: string, folderId: string) {
    this.context = { accountId, folderId };
    if (this.messages.length === 0) this.loading = true;
    try {
      const list = await api.listMessages(accountId, folderId, 0, PAGE);
      if (!this.isActive(accountId, folderId)) return;
      messageFlagsStore.syncFromServer(list);
      this.messages = list;
      this.hasMore = list.length >= PAGE;
    } catch (e) {
      console.error('Failed to load messages:', e);
    } finally {
      if (this.isActive(accountId, folderId)) this.loading = false;
    }
    // New mail, deletions and flag changes arrive via `refresh`.
    api.syncNow(accountId, folderId).catch(e => console.error('sync request failed:', e));
  }

  async loadMore() {
    const ctx = this.context;
    if (!ctx || this.loadingMore || this.loading || !this.hasMore) return;
    this.loadingMore = true;
    try {
      const more = await api.listMessages(ctx.accountId, ctx.folderId, this.messages.length, PAGE);
      if (!this.isActive(ctx.accountId, ctx.folderId)) return;
      messageFlagsStore.syncFromServer(more);
      const known = new Set(this.messages.map(m => m.id));
      this.messages = [...this.messages, ...more.filter(m => !known.has(m.id))];
      this.hasMore = more.length >= PAGE;
    } catch (e) {
      console.error('Failed to load more messages:', e);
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
    if (!this.isActive(accountId, folderId)) return;
    const limit = Math.max(PAGE, this.messages.length);
    try {
      const list = await api.listMessages(accountId, folderId, 0, limit);
      if (!this.isActive(accountId, folderId)) return;
      messageFlagsStore.syncFromServer(list);
      const sel = this.selectedId;
      const keep = sel !== null && this.selectedBody !== null && !list.some(m => m.id === sel)
        ? this.messages.find(m => m.id === sel)
        : undefined;
      this.messages = keep
        ? [...list, keep].sort((a, b) => b.date.localeCompare(a.date))
        : list;
      this.hasMore = list.length >= limit;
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
      if (!this.messages.some(m => m.id === id)) {
        this.messages = [...this.messages, removed].sort((a, b) => b.date.localeCompare(a.date));
      }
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
    this.hasMore     = true;
    this.loadingMore = false;
    this.context     = null;
  }
}

export const messageStore = new MessageStore();

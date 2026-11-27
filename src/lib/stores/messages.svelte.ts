import { SvelteSet } from 'svelte/reactivity';
import {
  api, errorMessage, isErrorKind,
  type DeletedMessage, type MessageBody, type MessageQuery, type MessageSort, type MessageSummary,
} from '$lib/api';
import { undoStore } from '$lib/stores/undo.svelte';
import { settingsStore } from '$lib/stores/settings.svelte';
import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';
import { folderStore } from '$lib/stores/folders.svelte';

const PAGE = 50;
/** Search results shown at once (no paging). */
const SEARCH_LIMIT = 300;

/** List filters (session only; the sort order is saved in settings). */
export interface ListFilter {
  unreadOnly:  boolean;
  flaggedOnly: boolean;
}

/** What the visible list was loaded for; replaced whenever any part changes. */
interface ListContext {
  accountId: string;
  /** Folder shown, and the one returned to when a search is cleared. */
  folderId:  string;
  query:     MessageQuery;
  /** Full-text search across the account's folders instead of the folder. */
  search?:   string;
}

/** Run `fn` over `items` with at most `limit` calls in flight. */
async function settleAll<T>(items: T[], limit: number, fn: (item: T) => Promise<unknown>) {
  const results: PromiseSettledResult<unknown>[] = new Array(items.length);
  let next = 0;
  const worker = async () => {
    while (next < items.length) {
      const i = next++;
      try {
        results[i] = { status: 'fulfilled', value: await fn(items[i]) };
      } catch (reason) {
        results[i] = { status: 'rejected', reason };
      }
    }
  };
  await Promise.all(Array.from({ length: Math.min(limit, items.length) }, worker));
  return results;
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
  /** Search box text; non-empty means the list shows search results. */
  searchText     = $state('');
  /** The server (Outlook) is being searched for older mail. */
  serverSearching = $state(false);
  /** Selected rows (Ctrl/Shift-click).  `selectedId` is the message shown. */
  selection      = new SvelteSet<number>();
  /** Where a Shift-click range starts. */
  private anchorId: number | null = null;

  private context: ListContext | null = null;
  private markReadTimer: ReturnType<typeof setTimeout> | null = null;
  /**
   * Ids deleted this session → the folder they were deleted from.  Hidden
   * from that folder's list so a refresh racing the server move can't bring
   * them back (ids are never reused).  Graph keeps the id when a message
   * moves to Trash, so it's only hidden where it was deleted.
   */
  private deleted = new Map<number, string>();
  /** Rows read from the cache so far (the offset for the next page). */
  private loadedRows = 0;

  selectedMessage = $derived(this.messages.find(m => m.id === this.selectedId));

  isSelected(id: number): boolean {
    return this.selection.has(id);
  }

  get multiSelected(): boolean {
    return this.selection.size > 1;
  }

  /** Ctrl/Cmd-click: add or remove one row. */
  toggleSelect(id: number) {
    if (this.selection.size === 0 && this.selectedId !== null) this.selection.add(this.selectedId);
    if (this.selection.has(id)) this.selection.delete(id);
    else this.selection.add(id);
    this.anchorId = id;
    if (this.selection.size === 1) {
      const only = [...this.selection][0];
      if (only !== this.selectedId) this.select(only);
    } else if (this.selection.size === 0) {
      this.clearSelection();
    }
  }

  /** Shift-click: select the rows from the anchor to `id`, in display order. */
  selectRange(id: number, displayOrder: number[]) {
    const anchor = this.anchorId ?? this.selectedId;
    const a = anchor === null ? -1 : displayOrder.indexOf(anchor);
    const b = displayOrder.indexOf(id);
    if (a === -1 || b === -1) {
      this.select(id);
      return;
    }
    this.selection.clear();
    for (const i of displayOrder.slice(Math.min(a, b), Math.max(a, b) + 1)) this.selection.add(i);
    if (this.selection.size === 1) this.select(id);
  }

  /** Ctrl+A: every loaded row. */
  selectAll(displayOrder: number[]) {
    if (displayOrder.length === 0) return;
    this.selection.clear();
    for (const i of displayOrder) this.selection.add(i);
    if (this.selection.size === 1) this.select(displayOrder[0]);
  }

  /** Back to a single selection: the open message if it was selected. */
  collapseSelection() {
    const open = this.selectedId;
    if (open !== null && this.selection.has(open)) this.select(open);
    else this.clearSelection();
  }

  /** Mark every selected message read or unread (undoable). */
  async setReadMany(ids: number[], read: boolean, undoable = true) {
    const changed = ids.filter(id => {
      const msg = this.messages.find(m => m.id === id);
      if (!msg || msg.is_read === read) return false;
      msg.is_read = read;
      return true;
    });
    if (changed.length === 0) return;
    if (undoable) {
      const n = changed.length;
      undoStore.push({
        label: `${n} message${n === 1 ? '' : 's'} marked as ${read ? 'read' : 'unread'}`,
        run: () => this.setReadMany(changed, !read, false),
      });
    }
    const results = await settleAll(changed, 4, id => api.setMessageRead(id, read));
    const failed = results.filter(r => r.status === 'rejected').length;
    if (failed) this.actionError = `Couldn't update ${failed} message${failed === 1 ? '' : 's'}.`;
  }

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

  get searching(): boolean {
    return !!this.context?.search;
  }

  /** Whether a change to this folder affects the visible list. */
  shows(accountId: string, folderId: string): boolean {
    if (this.context?.accountId !== accountId) return false;
    return this.searching || this.context.folderId === folderId;
  }

  /**
   * Show messages matching `text` across the account (cached mail first,
   * then anything older the server finds).  Empty text returns to the folder.
   */
  async search(text: string) {
    this.searchText = text;
    const ctx = this.context;
    if (!ctx) return;
    const search = text.trim() || undefined;
    if (search === ctx.search) return;
    this.context = { ...ctx, search };
    await this.readFirstPage();
    if (!search) return;

    const searchCtx = this.context;
    this.serverSearching = true;
    try {
      const added = await api.searchServer(ctx.accountId, search);
      if (added && this.context === searchCtx) await this.refresh(ctx.accountId, ctx.folderId);
    } catch (e) {
      console.error('Server search failed:', e);
    } finally {
      if (this.context === searchCtx) this.serverSearching = false;
    }
  }

  private visible(list: MessageSummary[]): MessageSummary[] {
    return list.filter(m => this.deleted.get(m.id) !== m.folder_id);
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
      const list = ctx.search
        ? await api.searchMessages(ctx.accountId, ctx.search, ctx.query, SEARCH_LIMIT)
        : await api.listMessages(ctx.accountId, ctx.folderId, ctx.query, 0, PAGE);
      if (this.context !== ctx) return;
      messageFlagsStore.syncFromServer(list);
      this.messages = this.visible(list);
      this.loadedRows = list.length;
      this.hasMore = !ctx.search && list.length >= PAGE;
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
    if (!ctx || !this.shows(accountId, folderId)) return;
    const limit = ctx.search ? SEARCH_LIMIT : Math.max(PAGE, this.loadedRows);
    try {
      const rows = ctx.search
        ? await api.searchMessages(accountId, ctx.search, ctx.query, limit)
        : await api.listMessages(accountId, folderId, ctx.query, 0, limit);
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
      for (const id of [...this.selection]) {
        if (!list.some(m => m.id === id)) this.selection.delete(id);
      }
      this.loadedRows = rows.length;
      this.hasMore = !ctx.search && rows.length >= limit;
      this.loading = false;
    } catch (e) {
      console.error('Failed to refresh messages:', e);
    }
  }

  async select(id: number) {
    if (this.markReadTimer) { clearTimeout(this.markReadTimer); this.markReadTimer = null; }

    this.selection.clear();
    this.selection.add(id);
    this.anchorId       = id;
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
        const folder = this.messages.find(m => m.id === id)?.folder_id;
        if (folder) this.deleted.set(id, folder);
        this.selection.delete(id);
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

  /** Delete (move to Trash) one message. */
  remove(id: number) {
    return this.removeMany([id]);
  }

  /** Delete the selected messages (or just the open one). */
  removeSelected() {
    const ids = this.selection.size > 0 ? [...this.selection] : this.selectedId !== null ? [this.selectedId] : [];
    return this.removeMany(ids);
  }

  /**
   * Delete (move to Trash).  Removed from the list immediately; if the open
   * message or the selection goes, the next message opens.  Anything the
   * server refuses comes back.
   */
  async removeMany(ids: number[]) {
    const before = this.messages;
    const position = new Map(before.map((m, i) => [m.id, i]));
    const doomed = ids.filter(id => position.has(id));
    if (doomed.length === 0) return;
    const gone = new Set(doomed);
    const firstIndex = Math.min(...doomed.map(id => position.get(id)!));
    const openRemoved = this.selectedId !== null && gone.has(this.selectedId);
    const selectionHit = [...this.selection].some(id => gone.has(id));

    for (const id of doomed) {
      this.deleted.set(id, before[position.get(id)!].folder_id);
      this.selection.delete(id);
    }
    this.messages = before.filter(m => !gone.has(m.id));
    if (openRemoved || selectionHit) {
      if (this.selection.size === 0) {
        const next = this.messages[firstIndex] ?? this.messages[firstIndex - 1];
        if (next) this.select(next.id);
        else this.clearSelection();
      } else if (this.selection.size === 1) {
        this.select([...this.selection][0]);
      }
    }

    // Deleting from Trash is permanent, so there's nothing to undo.
    const results = settleAll(doomed, 4, id => api.deleteMessage(id));
    const ctx = this.context;
    const inTrash = ctx !== null && folderStore.findSpecial(ctx.accountId, 'Trash')?.id === ctx.folderId;
    if (!inTrash) {
      const removed = doomed.map(id => ({ msg: before[position.get(id)!], index: position.get(id)! }));
      undoStore.push({
        label: doomed.length === 1 ? 'Message deleted' : `${doomed.length} messages deleted`,
        run: async () => {
          const settled = await results;
          const tokens = settled.flatMap((r, i) =>
            r.status === 'fulfilled' && r.value ? [{ token: r.value as DeletedMessage, ...removed[i] }] : []);
          await this.undoDeletes(tokens);
        },
      });
    }

    const settled = await results;
    const failures = doomed
      .map((id, i) => ({ id, result: settled[i] }))
      .filter((f): f is { id: number; result: PromiseRejectedResult } => f.result.status === 'rejected');
    if (failures.length === 0) {
      this.actionError = null;
      return;
    }
    for (const { id } of failures) {
      this.deleted.delete(id);
      this.messages = reinsert(this.messages, before[position.get(id)!], position.get(id)!);
    }
    const reason = errorMessage(failures[0].result.reason);
    console.error('Delete failed:', reason);
    this.actionError = failures.length === 1
      ? `Couldn't delete "${before[position.get(failures[0].id)!].subject || '(no subject)'}": ${reason}`
      : `Couldn't delete ${failures.length} messages: ${reason}`;
  }

  /** Move deleted messages back from Trash (Ctrl+Z after a delete). */
  private async undoDeletes(items: { token: DeletedMessage; msg: MessageSummary; index: number }[]) {
    const results = await settleAll(items, 4, item => api.undoDelete(item.token));
    let restored = 0;
    items.forEach(({ token, msg, index }, i) => {
      if (results[i].status !== 'fulfilled') return;
      restored++;
      // Graph keeps the local id: show it again right away.  Otherwise the
      // message comes back with the folder's next sync.
      if (token.message_id === null) return;
      this.deleted.delete(token.message_id);
      if (this.isActive(token.account_id, token.folder_id)) {
        this.messages = reinsert(this.messages, msg, index);
      }
    });
    const failed = results.find((r): r is PromiseRejectedResult => r.status === 'rejected');
    if (failed) {
      throw new Error(restored ? `${items.length - restored} couldn't be restored: ${errorMessage(failed.reason)}`
                               : errorMessage(failed.reason));
    }
  }

  clearSelection() {
    if (this.markReadTimer) { clearTimeout(this.markReadTimer); this.markReadTimer = null; }
    this.selection.clear();
    this.anchorId       = null;
    this.selectedId     = null;
    this.selectedBody   = null;
    this.selectedImages = {};
    this.bodyError      = null;
  }

  clear() {
    this.clearSelection();
    this.searchText      = '';
    this.serverSearching = false;
    this.messages    = [];
    this.loadedRows  = 0;
    this.hasMore     = true;
    this.loadingMore = false;
    this.context     = null;
  }
}

export const messageStore = new MessageStore();

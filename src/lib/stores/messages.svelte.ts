import { SvelteSet } from 'svelte/reactivity';
import { groupConversations, sortRows, type ConversationRow } from '$lib/messageList';
import {
  api, errorMessage,
  type DeletedMessage, type FolderRef, type MessageAttachment, type MessageBody, type MessageQuery, type MessageSort,
  type MessageSummary, type ReportKind, type SearchHit,
} from '$lib/api';
import { undoStore } from '$lib/stores/undo.svelte';
import { settingsStore } from '$lib/stores/settings.svelte';
import { uiStore } from '$lib/stores/ui.svelte';
import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';
import { folderStore, UNIFIED_FOLDER } from '$lib/stores/folders.svelte';
import { accountStore } from '$lib/stores/accounts.svelte';

const PAGE = 50;
/** Messages downloaded per "Load older from server". */
const OLDER_BATCH = 50;
/** Search results shown at once (no paging). */
const SEARCH_LIMIT = 300;

/** List filters (session only; the sort order is saved in settings). */
export interface ListFilter {
  unreadOnly:  boolean;
  flaggedOnly: boolean;
}

/** Where a search looks: every mail account, one account, or one folder. */
export type SearchScope =
  | { kind: 'all' }
  | { kind: 'account'; accountId: string }
  | { kind: 'folder'; accountId: string; folderId: string };

/** The search results' tabs (Mail and Attachments are message lists). */
export type SearchTab = 'mail' | 'attachments' | 'people' | 'events';

interface SearchSpec {
  text:            string;
  scope:           SearchScope;
  attachmentsOnly: boolean;
}

/** What the visible list was loaded for; replaced whenever any part changes. */
interface ListContext {
  /** Account shown; '' for All Inboxes. */
  accountId: string;
  /** Folder shown, and the one returned to when a search is cleared. */
  folderId:  string;
  /** All Inboxes: the folders it combines (one per account). */
  sources?:  FolderRef[];
  query:     MessageQuery;
  /** Search results (across the scope's folders) instead of the folder. */
  search?:   SearchSpec;
}

/** An action that takes messages out of the folder: delete or report. */
interface MoveOp {
  run:      (id: number) => Promise<DeletedMessage | null>;
  /** Toast text for `n` messages, e.g. "3 messages deleted". */
  done:     (n: number) => string;
  /** Error text: "Couldn't {verb} …". */
  verb:     string;
  /** Offer Undo (not after a permanent delete). */
  undoable: boolean;
}

const REPORTED: Record<ReportKind, string> = {
  junk:     'reported as junk',
  phishing: 'reported as phishing',
  not_junk: 'moved to Inbox',
};

/** Key of a conversation (conversation ids are only unique within an account). */
export function threadKey(m: Pick<MessageSummary, 'account_id' | 'conversation_id'>): string {
  return `${m.account_id}\u0000${m.conversation_id ?? ''}`;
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
  /** Files attached to the open message (listed after its body loads). */
  selectedAttachments = $state<MessageAttachment[]>([]);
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
  /** Where the search looks, and which results tab shows. */
  searchScope    = $state<SearchScope>({ kind: 'all' });
  searchTab      = $state<SearchTab>('mail');
  /** Close matches, listed after the results. */
  related        = $state<MessageSummary[]>([]);
  /** What matched in each result, where its row can't show it (by message id). */
  searchHits     = $state<Record<number, SearchHit>>({});
  /** Words to mark in the results. */
  highlight      = $state<string[]>([]);
  /** Parts of the search the backend couldn't read. */
  searchWarnings = $state<string[]>([]);
  /** Mail from beyond the sync window is being downloaded. */
  loadingOlder   = $state(false);
  olderError     = $state<string | null>(null);
  /** Folders (`account/folder`) whose server had nothing older, this session. */
  private olderDone = new SvelteSet<string>();
  /** Selected rows (Ctrl/Shift-click).  `selectedId` is the message shown. */
  selection      = new SvelteSet<number>();
  /** Where a Shift-click range starts. */
  private anchorId: number | null = null;

  // Raw: replaced whole (never changed in place), and compared by identity.
  private context = $state.raw<ListContext | null>(null);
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

  /**
   * Conversations opened so far (expanded in the list, or the open
   * message's), by `threadKey`: every message across folders, newest
   * first, one copy each.
   */
  threads  = $state<Record<string, MessageSummary[]>>({});
  /**
   * Drafts in those conversations saved elsewhere (another device or app;
   * drafts written here are in `draftStore`), by `threadKey`, newest first.
   */
  threadDrafts = $state<Record<string, MessageSummary[]>>({});
  /** Conversations expanded in the list (`threadKey`s). */
  expanded = new SvelteSet<string>();
  /** Messages whose remote images the user chose to show this session. */
  imagesShown = new SvelteSet<number>();

  /**
   * Whether a message may load images (and CSS, fonts) from the internet:
   * remote content tells the sender you opened it, when, and from where.
   */
  remoteAllowed(m: MessageSummary | undefined): boolean {
    if (settingsStore.general.remoteImages === 'always') return true;
    if (!m) return false;
    return this.imagesShown.has(m.id) || this.isMine(m)
      || settingsStore.general.imageSenders.includes(m.from_address.toLowerCase());
  }

  /** Always load remote images from this message's sender. */
  trustSender(m: MessageSummary) {
    const address = m.from_address.toLowerCase();
    const list = settingsStore.general.imageSenders;
    if (address && !list.includes(address)) settingsStore.setGeneral({ imageSenders: [...list, address] });
  }

  /** List rows: one per conversation (its newest message stands for it). */
  rows = $derived.by((): ConversationRow[] => {
    const isPinned = (m: MessageSummary) => messageFlagsStore.isPinned(m.id);
    return settingsStore.general.conversationView && !this.context?.search
      ? groupConversations(this.messages, this.sort, isPinned)
      : sortRows(this.messages.map(m => ({ head: m, members: [m], pinned: isPinned(m) })), this.sort);
  });

  private rowByHead = $derived(new Map(this.rows.map(r => [r.head.id, r])));

  /** The open message: from the list, or from a conversation (e.g. Sent). */
  selectedMessage = $derived(this.selectedId === null ? undefined : this.find(this.selectedId));

  /** A loaded message by id (list first, close matches, then conversations). */
  find(id: number): MessageSummary | undefined {
    return this.messages.find(m => m.id === id)
      ?? this.related.find(m => m.id === id)
      ?? Object.values(this.threads).flat().find(m => m.id === id);
  }

  /** Sent by the account: in its Sent folder, or from its address. */
  isMine(m: MessageSummary): boolean {
    if (folderStore.findSpecial(m.account_id, 'Sent')?.id === m.folder_id) return true;
    const email = accountStore.accounts.find(a => a.id === m.account_id)?.email;
    return !!email && m.from_address.toLowerCase() === email.toLowerCase();
  }

  /**
   * Your reply (or forward) to `m`: the next message in its conversation,
   * when you sent it.  Needs the conversation loaded (`loadThread`).
   */
  replyOf(m: MessageSummary): MessageSummary | undefined {
    const thread = this.threadOf(m);
    if (!thread || this.isMine(m)) return undefined;
    const sent = Date.parse(m.date);
    let next: MessageSummary | undefined;
    for (const other of thread) {
      const at = Date.parse(other.date);
      const same = other.id === m.id || (!!m.internet_message_id && other.internet_message_id === m.internet_message_id);
      if (same || at <= sent) continue;
      if (!next || at < Date.parse(next.date)) next = other;
    }
    return next && this.isMine(next) ? next : undefined;
  }

  /** The row a list message heads, if it heads one. */
  rowOf(id: number): ConversationRow | undefined {
    return this.rowByHead.get(id);
  }

  /** Pin a row (its head), or unpin it: every pinned message in its conversation. */
  togglePinRow(id: number) {
    const row = this.rowOf(id);
    if (!row?.pinned) return messageFlagsStore.togglePin(id);
    for (const m of row.members) {
      if (messageFlagsStore.isPinned(m.id)) messageFlagsStore.togglePin(m.id);
    }
  }

  /** Ids with every conversation row among them widened to its messages in this folder. */
  withConversations(ids: number[]): number[] {
    return [...new Set(ids.flatMap(id => this.rowOf(id)?.members.map(m => m.id) ?? [id]))];
  }

  /** The selection (or the open message), conversations included. */
  selectedIds(): number[] {
    const ids = this.selection.size > 0 ? [...this.selection] : this.selectedId !== null ? [this.selectedId] : [];
    return this.withConversations(ids);
  }

  /** Drafts in a message's conversation saved on another device or app, newest first. */
  draftsOf(m: MessageSummary): MessageSummary[] {
    return m.conversation_id ? (this.threadDrafts[threadKey(m)] ?? []) : [];
  }

  /**
   * Delete a draft saved elsewhere (it's in Drafts, shown under its
   * conversation): it moves to Trash, with Undo.
   */
  async removeThreadDraft(m: MessageSummary) {
    if (!m.conversation_id) return;
    const key = threadKey(m);
    const reload = () => this.loadThread(m.account_id, m.conversation_id!);
    this.threadDrafts[key] = (this.threadDrafts[key] ?? []).filter(d => d.id !== m.id);
    try {
      const token = await api.deleteMessage(m.id);
      undoStore.push({
        label: 'Draft deleted',
        run: async () => {
          if (token) await api.undoDelete(token);
          await reload();
        },
      });
    } catch (e) {
      this.actionError = `Couldn't delete the draft: ${errorMessage(e)}`;
    }
    reload();
  }

  /** A message's conversation, once loaded. */
  threadOf(m: MessageSummary): MessageSummary[] | undefined {
    return m.conversation_id ? this.threads[threadKey(m)] : undefined;
  }

  isExpanded(m: MessageSummary): boolean {
    return !!m.conversation_id && this.expanded.has(threadKey(m));
  }

  /** Show or hide a list row's conversation. */
  toggleExpanded(m: MessageSummary) {
    if (!m.conversation_id) return;
    const key = threadKey(m);
    if (this.expanded.has(key)) {
      this.expanded.delete(key);
    } else {
      this.expanded.add(key);
      this.loadThread(m.account_id, m.conversation_id);
    }
  }

  /** Whether the list shows this folder of this account (All Inboxes: one of its Inboxes). */
  inView(accountId: string, folderId: string): boolean {
    const ctx = this.context;
    if (!ctx) return false;
    if (ctx.sources) return ctx.sources.some(s => s.account_id === accountId && s.folder_id === folderId);
    return ctx.accountId === accountId && ctx.folderId === folderId;
  }

  /** Whether the list draws from this account. */
  private covers(accountId: string): boolean {
    const ctx = this.context;
    if (!ctx) return false;
    if (ctx.search && this.scopeAccounts(ctx.search.scope).includes(accountId)) return true;
    return ctx.sources ? ctx.sources.some(s => s.account_id === accountId) : ctx.accountId === accountId;
  }

  /** The accounts a search scope covers. */
  scopeAccounts(scope: SearchScope): string[] {
    return scope.kind === 'all' ? accountStore.mailAccounts.map(a => a.id) : [scope.accountId];
  }

  /** Where a new search looks: the open account (or every account from All Inboxes). */
  defaultScope(): SearchScope {
    const ctx = this.context;
    return !ctx || ctx.sources || !ctx.accountId ? { kind: 'all' } : { kind: 'account', accountId: ctx.accountId };
  }

  /** Read a conversation from the cache (all folders). */
  async loadThread(accountId: string, conversationId: string) {
    if (!this.covers(accountId)) return;
    const key = threadKey({ account_id: accountId, conversation_id: conversationId });
    try {
      const [list, drafts] = await Promise.all([
        api.listConversation(accountId, conversationId),
        api.listConversationDrafts(accountId, conversationId),
      ]);
      if (!this.covers(accountId)) return;
      this.threadDrafts[key] = drafts;
      // One copy per message (Gmail keeps copies under several labels),
      // preferring the one in the list's folder.
      const byKey = new Map<string, MessageSummary>();
      for (const m of list) {
        const id = m.internet_message_id ?? `#${m.id}`;
        const seen = byKey.get(id);
        if (!seen || (!this.inView(seen.account_id, seen.folder_id) && this.inView(m.account_id, m.folder_id))) {
          byKey.set(id, m);
        }
      }
      messageFlagsStore.syncFromServer(list);
      this.threads[key] = [...byKey.values()];
    } catch (e) {
      console.error('Failed to load conversation:', e);
    }
  }

  /** Re-read the conversations already loaded (after sync changed the cache). */
  private refreshThreads() {
    for (const list of Object.values(this.threads)) {
      const m = list[0];
      if (m?.conversation_id) this.loadThread(m.account_id, m.conversation_id);
    }
  }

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
      const copies = this.copies(id);
      if (copies.length === 0 || copies.every(m => m.is_read === read)) return false;
      for (const m of copies) m.is_read = read;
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
    return this.inView(accountId, folderId);
  }

  /** All Inboxes is shown. */
  get unified(): boolean {
    return !!this.context?.sources;
  }

  get searching(): boolean {
    return !!this.context?.search;
  }

  /** The folder a search can be narrowed to (the folder open before it). */
  get searchableFolder(): FolderRef | null {
    const ctx = this.context;
    return ctx && !ctx.sources && ctx.accountId ? { account_id: ctx.accountId, folder_id: ctx.folderId } : null;
  }

  /**
   * Whether a change to this folder affects the visible list.  New mail in
   * Sent changes the list's conversations (a reply joins its thread) and
   * the reply / forward arrows on its rows.
   */
  shows(accountId: string, folderId: string): boolean {
    if (!this.covers(accountId)) return false;
    if (this.searching || this.inView(accountId, folderId)) return true;
    return folderStore.findSpecial(accountId, 'Sent')?.id === folderId;
  }

  /** Accounts the list draws from. */
  private accountIds(ctx: ListContext): string[] {
    return ctx.sources ? ctx.sources.map(s => s.account_id) : [ctx.accountId];
  }

  /** Read rows for a list context from the cache (search results: see `fetchSearch`). */
  private async fetch(ctx: ListContext, offset: number, limit: number): Promise<MessageSummary[]> {
    if (ctx.search) return this.fetchSearch(ctx, ctx.search, limit);
    return ctx.sources
      ? api.listUnifiedMessages(ctx.sources, ctx.query, offset, limit)
      : api.listMessages(ctx.accountId, ctx.folderId, ctx.query, offset, limit);
  }

  /**
   * Search results for a context; the close matches, what matched and the
   * words to mark are kept for the list as they arrive.
   */
  private async fetchSearch(ctx: ListContext, spec: SearchSpec, limit: number): Promise<MessageSummary[]> {
    const scope = spec.scope;
    const results = await api.searchMail({
      account_ids:      this.scopeAccounts(scope),
      folder:           scope.kind === 'folder' ? { account_id: scope.accountId, folder_id: scope.folderId } : null,
      text:             spec.text,
      query:            ctx.query,
      attachments_only: spec.attachmentsOnly,
      limit,
    });
    if (this.context === ctx) {
      messageFlagsStore.syncFromServer(results.related);
      this.related = results.related.filter(m => this.deleted.get(m.id) !== m.folder_id);
      this.searchHits = Object.fromEntries(results.hits.map(h => [h.message_id, h]));
      this.highlight = results.highlight;
      this.searchWarnings = results.warnings;
    }
    return results.messages;
  }

  /**
   * Show messages matching `text` (cached mail first, then anything older
   * the server finds) in the search scope, on the Mail or Attachments tab.
   * Empty text returns to the folder.
   */
  async search(text: string) {
    this.searchText = text;
    const ctx = this.context;
    if (!ctx) return;
    const trimmed = text.trim();
    if (!trimmed) {
      if (!ctx.search) return;
      this.related = [];
      this.searchHits = {};
      this.highlight = [];
      this.searchWarnings = [];
      this.searchTab = 'mail';
      this.context = { ...ctx, search: undefined };
      await this.readFirstPage();
      return;
    }
    if (!ctx.search) this.searchScope = this.defaultScope();
    const search: SearchSpec = { text: trimmed, scope: this.searchScope, attachmentsOnly: this.searchTab === 'attachments' };
    const same = ctx.search && ctx.search.text === search.text && ctx.search.attachmentsOnly === search.attachmentsOnly
      && JSON.stringify(ctx.search.scope) === JSON.stringify(search.scope);
    if (same) return;
    this.context = { ...ctx, search };
    await this.readFirstPage();

    const searchCtx = this.context;
    this.serverSearching = true;
    try {
      const added = await Promise.all(this.scopeAccounts(search.scope).map(id => api.searchServer(id, trimmed).catch(e => {
        console.error('Server search failed:', e);
        return 0;
      })));
      if (added.some(n => n) && this.context === searchCtx) await this.reload();
    } catch (e) {
      console.error('Server search failed:', e);
    } finally {
      if (this.context === searchCtx) this.serverSearching = false;
    }
  }

  /** Search somewhere else (re-runs the open search). */
  setSearchScope(scope: SearchScope) {
    this.searchScope = scope;
    if (this.context?.search) this.search(this.context.search.text);
  }

  /** Show another results tab (Mail and Attachments re-run the search). */
  setSearchTab(tab: SearchTab) {
    this.searchTab = tab;
    if ((tab === 'mail' || tab === 'attachments') && this.context?.search) this.search(this.context.search.text);
  }

  private visible(list: MessageSummary[]): MessageSummary[] {
    return list.filter(m => this.deleted.get(m.id) !== m.folder_id);
  }

  /**
   * Whether the list can offer older mail from the server: a plain folder
   * view (no search or filter) with every cached message loaded, and the
   * server holding more than the cache (`total`: its message count).
   */
  canLoadOlder(total: number | null | undefined): boolean {
    const ctx = this.context;
    if (!ctx || ctx.sources || ctx.search || this.hasMore || this.loading) return false;
    if (this.filter.unreadOnly || this.filter.flaggedOnly) return false;
    if (this.olderDone.has(`${ctx.accountId}/${ctx.folderId}`)) return false;
    return total == null || total > this.loadedRows;
  }

  /** Download older mail than the cache holds (beyond the sync window). */
  async loadOlder() {
    const ctx = this.context;
    if (!ctx || ctx.sources || ctx.search || this.loadingOlder) return;
    this.loadingOlder = true;
    this.olderError = null;
    try {
      const added = await api.loadOlderMessages(ctx.accountId, ctx.folderId, OLDER_BATCH);
      if (this.context !== ctx) return;
      if (added === 0) {
        this.olderDone.add(`${ctx.accountId}/${ctx.folderId}`);
        return;
      }
      this.loadedRows += added;
      await this.reload();
      // Everything cached is loaded now (the new rows were the end of it).
      if (this.context === ctx) this.hasMore = false;
    } catch (e) {
      if (this.context === ctx) this.olderError = errorMessage(e);
    } finally {
      this.loadingOlder = false;
    }
  }

  /** Opening a folder ends a search. */
  private endSearch() {
    this.searchText = '';
    this.serverSearching = false;
    this.related = [];
    this.searchHits = {};
    this.highlight = [];
    this.searchWarnings = [];
    this.searchTab = 'mail';
  }

  /** Show a folder from the cache and ask sync to refresh it now. */
  async load(accountId: string, folderId: string) {
    this.olderError = null;
    this.endSearch();
    if (this.unified || this.context?.accountId !== accountId) {
      this.threads = {};
      this.threadDrafts = {};
      this.expanded.clear();
    }
    this.context = { accountId, folderId, query: this.currentQuery() };
    await this.readFirstPage();
    // New mail, deletions and flag changes arrive via `refresh`.
    api.syncNow(accountId, folderId).catch(e => console.error('sync request failed:', e));
  }

  /** Show All Inboxes: several accounts' Inboxes as one list. */
  async loadUnified(sources: FolderRef[]) {
    this.endSearch();
    if (!this.unified) {
      this.threads = {};
      this.threadDrafts = {};
      this.expanded.clear();
    }
    this.context = { accountId: '', folderId: UNIFIED_FOLDER, sources, query: this.currentQuery() };
    await this.readFirstPage();
    for (const s of sources) {
      api.syncNow(s.account_id, s.folder_id).catch(e => console.error('sync request failed:', e));
    }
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
      const list = await this.fetch(ctx, 0, ctx.search ? SEARCH_LIMIT : PAGE);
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
      const more = await this.fetch(ctx, this.loadedRows, PAGE);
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
    if (!this.shows(accountId, folderId)) {
      // A draft saved elsewhere arrived or went: the open conversations say so.
      if (this.covers(accountId) && folderStore.findSpecial(accountId, 'Drafts')?.id === folderId) this.refreshThreads();
      return;
    }
    await this.reload();
  }

  /** Re-read the visible list (and loaded conversations) at its loaded depth. */
  private async reload() {
    const ctx = this.context;
    if (!ctx) return;
    this.refreshThreads();
    const limit = ctx.search ? SEARCH_LIMIT : Math.max(PAGE, this.loadedRows);
    try {
      const rows = await this.fetch(ctx, 0, limit);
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
    this.selectedAttachments = [];
    this.bodyError      = null;
    this.bodyLoading    = true;

    // Mark as read per settings (0 = instantly, >0 = delay in seconds, -1 =
    // never), once it shows: with the reading pane set to Fill a row can be selected
    // without being opened.
    const delay = settingsStore.general.markReadAfter;
    if (delay === 0) {
      if (uiStore.messageShown) this.markRead(id);
    } else if (delay > 0) {
      this.markReadTimer = setTimeout(() => {
        this.markReadTimer = null;
        if (this.selectedId === id && uiStore.messageShown) this.markRead(id);
      }, delay * 1000);
    }

    // Its conversation, for "You replied on ..." in the viewer.
    const opened = this.find(id);
    if (opened?.conversation_id && opened.thread_count > 1 && !this.threadOf(opened)) {
      this.loadThread(opened.account_id, opened.conversation_id);
    }

    try {
      const body = await api.getMessageBody(id);
      if (this.selectedId !== id) return;
      this.selectedBody = body;
    } catch (e) {
      if (this.selectedId !== id) return;
      // Not found too: the message stays listed (it may only just have
      // arrived and not be on every connection yet); the folder syncs, and
      // the list drops it if it's really gone.
      this.bodyError = String(e instanceof Error ? e.message : e);
      return;
    } finally {
      if (this.selectedId === id) this.bodyLoading = false;
    }

    // Inline images and the file list are cached with the body; load them
    // after the text shows.
    api.getMessageImages(id)
      .then(images => { if (this.selectedId === id) this.selectedImages = images; })
      .catch(() => { /* images just won't substitute */ });
    api.listMessageAttachments(id)
      .then(files => { if (this.selectedId === id) this.selectedAttachments = files; })
      .catch(e => console.error('Failed to list attachments:', e));
  }

  /** Mark read locally and on the server (no-op if already read). */
  private markRead(id: number) {
    const copies = this.copies(id);
    if (copies.length === 0 || copies.every(m => m.is_read)) return;
    for (const m of copies) m.is_read = true;
    api.setMessageRead(id, true).catch(e => console.error('Failed to mark message as read:', e));
  }

  setRead(id: number, read: boolean) {
    for (const m of this.copies(id)) m.is_read = read;
    api.setMessageRead(id, read).catch(e => console.error('Failed to update read state:', e));
  }

  /** Every loaded row object for a message (the list and conversations hold their own). */
  private copies(id: number): MessageSummary[] {
    return [this.messages, ...Object.values(this.threads)].flatMap(list => list.filter(m => m.id === id));
  }

  /** Delete (move to Trash) one message. */
  remove(id: number) {
    return this.removeMany([id]);
  }

  /** Delete the selected rows (whole conversations), or the open message. */
  removeSelected() {
    return this.removeMany(this.selectedIds());
  }

  /** Delete a list row: the conversation's messages in this folder. */
  removeRow(id: number) {
    return this.removeMany(this.withConversations([id]));
  }

  /**
   * Report messages as junk or phishing (they move to Junk) or as not junk
   * (to the Inbox).  `ids` as for `removeMany`; pass `selectedIds()` or
   * `withConversations([id])` to report whole conversations.
   */
  report(ids: number[], kind: ReportKind) {
    const what = REPORTED[kind];
    return this.removeMany(ids, {
      run:      id => api.reportMessage(id, kind),
      done:     n => (n === 1 ? `Message ${what}` : `${n} messages ${what}`),
      verb:     kind === 'not_junk' ? 'move' : 'report',
      undoable: true,
    });
  }

  /** Deleting from Trash is permanent, so there's nothing to undo. */
  private deleteOp(): MoveOp {
    const ctx = this.context;
    const inTrash = ctx !== null && !ctx.sources && folderStore.findSpecial(ctx.accountId, 'Trash')?.id === ctx.folderId;
    return {
      run:      id => api.deleteMessage(id),
      done:     n => (n === 1 ? 'Message deleted' : `${n} messages deleted`),
      verb:     'delete',
      undoable: !inTrash,
    };
  }

  /**
   * Delete (move to Trash), or another move out of the folder (`op`).
   * Removed from the list immediately; if the open message or the selection
   * goes, the next message opens.  Anything the server refuses comes back.
   */
  async removeMany(ids: number[], op: MoveOp = this.deleteOp()) {
    const before = this.messages;
    const position = new Map(before.map((m, i) => [m.id, i]));
    // Messages opened from a conversation (e.g. a reply in Sent).
    const elsewhere = ids.filter(id => !position.has(id) && this.find(id));
    if (elsewhere.length) {
      // (It reads the messages before its first await.)
      this.removeFromThreads(elsewhere, op);
      // Close matches in search results go from their list too.
      const set = new Set(elsewhere);
      this.related = this.related.filter(m => !set.has(m.id));
    }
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

    const results = settleAll(doomed, 4, op.run);
    if (op.undoable) {
      const removed = doomed.map(id => ({ msg: before[position.get(id)!], index: position.get(id)! }));
      undoStore.push({
        label: op.done(doomed.length),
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
    console.error(`Couldn't ${op.verb}:`, reason);
    this.actionError = failures.length === 1
      ? `Couldn't ${op.verb} "${before[position.get(failures[0].id)!].subject || '(no subject)'}": ${reason}`
      : `Couldn't ${op.verb} ${failures.length} messages: ${reason}`;
  }

  /** Delete (or `op`) messages that are only shown in a conversation, not the list. */
  private async removeFromThreads(ids: number[], op: MoveOp) {
    const gone = new Set(ids);
    const doomed = ids.map(id => this.find(id)!);
    for (const [key, list] of Object.entries(this.threads)) {
      this.threads[key] = list.filter(m => !gone.has(m.id));
    }
    if (this.selectedId !== null && gone.has(this.selectedId)) {
      // Back to the conversation's row in the list, if it's there.
      const open = doomed.find(m => m.id === this.selectedId);
      const head = open?.conversation_id
        ? this.rows.find(r => r.head.conversation_id && threadKey(r.head) === threadKey(open))?.head
        : undefined;
      if (head) this.select(head.id);
      else this.clearSelection();
    }

    const results = settleAll(ids, 4, op.run);
    // Always offered: they're from other folders than the one shown.
    undoStore.push({
      label: op.done(ids.length),
      run: async () => {
        const settled = await results;
        const tokens = settled.flatMap(r => (r.status === 'fulfilled' && r.value ? [r.value as DeletedMessage] : []));
        const restored = await settleAll(tokens, 4, token => api.undoDelete(token));
        this.refreshThreads();
        const failed = restored.find((r): r is PromiseRejectedResult => r.status === 'rejected');
        if (failed) throw new Error(errorMessage(failed.reason));
      },
    });
    const failed = (await results).find((r): r is PromiseRejectedResult => r.status === 'rejected');
    this.refreshThreads();
    if (failed) this.actionError = `Couldn't ${op.verb}: ${errorMessage(failed.reason)}`;
  }

  /** Move deleted (or reported) messages back (Ctrl+Z). */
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
    this.selectedAttachments = [];
    this.bodyError      = null;
  }

  clear() {
    this.clearSelection();
    this.threads = {};
    this.threadDrafts = {};
    this.expanded.clear();
    this.searchText      = '';
    this.serverSearching = false;
    this.related         = [];
    this.searchHits      = {};
    this.highlight       = [];
    this.searchWarnings  = [];
    this.searchTab       = 'mail';
    this.messages    = [];
    this.loadedRows  = 0;
    this.hasMore     = true;
    this.loadingMore = false;
    this.context     = null;
  }
}

export const messageStore = new MessageStore();

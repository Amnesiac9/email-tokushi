import { api, type Folder, type FolderIdChange, type FolderRef } from '$lib/api';
import { PREF_FAVORITE_ORDER, PREF_FOLDER_PREFS, readPref, writePref } from '$lib/stores/persist';
import { accountStore } from '$lib/stores/accounts.svelte';
import { settingsStore } from '$lib/stores/settings.svelte';

/** `activeFolder` while All Inboxes (the unified inbox) is shown. */
export const UNIFIED_FOLDER = '__all_inboxes__';

/** A favorite's key across accounts (account ids hold no `/`). */
export function favoriteKey(accountId: string, folderId: string): string {
  return `${accountId}/${folderId}`;
}

export function parseFavoriteKey(key: string): { accountId: string; folderId: string } {
  const i = key.indexOf('/');
  return { accountId: key.slice(0, i), folderId: key.slice(i + 1) };
}

/**
 * The Favorites order: the saved one (`saved`, keys), keeping only current
 * favorites (`current`, in account order), with any it doesn't have yet
 * placed after their account's last favorite, or before the first favorite
 * of a later account.  With nothing saved, that's account order.
 */
export function mergeFavoriteOrder(saved: string[], current: string[], accountOrder: string[]): string[] {
  const live = new Set(current);
  const out = saved.filter((k, i) => live.has(k) && saved.indexOf(k) === i);
  const placed = new Set(out);
  const accountOf = (k: string) => parseFavoriteKey(k).accountId;
  for (const key of current) {
    if (placed.has(key)) continue;
    const account = accountOf(key);
    let at = out.map(accountOf).lastIndexOf(account) + 1;
    if (at === 0) {
      const later = new Set(accountOrder.slice(accountOrder.indexOf(account) + 1));
      at = out.findIndex(k => later.has(accountOf(k)));
      if (at === -1) at = out.length;
    }
    out.splice(at, 0, key);
    placed.add(key);
  }
  return out;
}

/**
 * The folder the account uses for a special use: the built-in one when
 * several have it (a user's `Projects/Archive` beside `Archive`).
 */
function special(folders: Folder[], use: string): Folder | undefined {
  return folders.find(f => f.system && f.special_use === use) ?? folders.find(f => f.special_use === use);
}

/** A folder being dragged in the sidebar (between Favorites and an account). */
export interface FolderDrag {
  accountId: string;
  folderId:  string;
  from:      'favorites' | 'account';
}

// ── Types ──────────────────────────────────────────────────────────────────────

/** Sidebar layout per account.  Folder entries are folder ids. */
interface AccountFolderPrefs {
  favorites:    string[];   // ordered favorite folder ids
  order:        string[];   // custom order for non-favorite folders
  /** The account's non-favorite folders are shown in the sidebar. */
  moreExpanded: boolean;
  /** Icon colour per folder id (`#rrggbb`). */
  colors?:      Record<string, string>;
}

type AllPrefs = Record<string, AccountFolderPrefs>;

// ── Store ──────────────────────────────────────────────────────────────────────

class FolderStore {
  /** Id of the folder shown in the message list. */
  activeFolder = $state('INBOX');
  loading      = $state(false);
  error        = $state<string | null>(null);

  // ── Per-account folder cache (drives the multi-account sidebar) ───────────
  folderCache        = $state<Record<string, Folder[]>>({});
  folderLoadingCache = $state<Record<string, boolean>>({});

  private _prefs = $state<AllPrefs>({});
  /** Favorites across accounts in the order the user arranged them (keys). */
  private _favoriteOrder = $state<string[]>([]);

  /** Prefs are loaded into this instance (see `settingsStore`): only then are they saved. */
  private hydrated = false;

  /** Load saved sidebar prefs.  Call once after `loadPersistedState()`. */
  hydrate() {
    this.hydrated = true;
    this._prefs = readPref<AllPrefs>(PREF_FOLDER_PREFS) ?? {};
    this._favoriteOrder = readPref<string[]>(PREF_FAVORITE_ORDER) ?? [];
  }

  /** Folder being dragged in the sidebar, if any. */
  drag = $state<FolderDrag | null>(null);

  // ── Derived ───────────────────────────────────────────────────────────────
  /** The open folder (folder ids are only unique within an account). */
  private activeFolderInfo = $derived(
    this.getFolders(accountStore.activeAccountId ?? '').find(f => f.id === this.activeFolder)
  );

  /** All Inboxes is shown. */
  unified = $derived(this.activeFolder === UNIFIED_FOLDER);

  /** Whether a folder of an account is the one shown. */
  isActive(accountId: string, folderId: string): boolean {
    return !this.unified && accountStore.activeAccountId === accountId && this.activeFolder === folderId;
  }

  /** Accounts in All Inboxes, in account order. */
  unifiedAccounts = $derived(
    accountStore.mailAccounts.filter(a => !settingsStore.general.unifiedExcluded.includes(a.id))
  );

  /** The Inboxes All Inboxes combines (accounts whose folders are known). */
  unifiedSources = $derived.by((): FolderRef[] =>
    this.unifiedAccounts.flatMap(a => {
      const inbox = this.findSpecial(a.id, 'Inbox');
      return inbox ? [{ account_id: a.id, folder_id: inbox.id }] : [];
    }));

  /** Unread messages across All Inboxes. */
  unifiedUnread = $derived(
    this.unifiedSources.reduce((n, s) => n + (this.findSpecial(s.account_id, 'Inbox')?.unread_count ?? 0), 0)
  );

  /** Unread Inbox mail in the accounts that notify (the tray dot). */
  notifyUnread = $derived(
    accountStore.mailAccounts
      .filter(a => settingsStore.getAccountSettings(a.id).notify)
      .reduce((n, a) => n + (this.findSpecial(a.id, 'Inbox')?.unread_count ?? 0), 0)
  );

  /** True when the active folder is a Drafts mailbox. */
  isDraftsFolder = $derived(this.activeFolderInfo?.special_use === 'Drafts');

  /** Display name of the active folder (last path segment). */
  activeFolderName = $derived.by(() => {
    if (this.unified) return 'All Inboxes';
    const f = this.activeFolderInfo;
    if (!f) return this.activeFolder;
    return f.name.split(f.delimiter ?? '/').pop() ?? f.name;
  });

  // ── Folder loading ─────────────────────────────────────────────────────────

  /** Load the cached folder list (background sync keeps it current). */
  async load(accountId: string) {
    this.loading = true;
    this.error   = null;
    this.folderLoadingCache[accountId] = true;
    try {
      const loaded = await api.listFolders(accountId);
      this.folderCache[accountId] = loaded;
      this._reconcilePrefs(accountId, loaded);
    } catch (e) {
      this.error = String(e);
      console.error('Failed to load folders:', e);
    } finally {
      this.loading = false;
      this.folderLoadingCache[accountId] = false;
    }
  }

  private countTimers = new Map<string, ReturnType<typeof setTimeout>>();

  /** Re-read an account's folders (for unread counts) soon; bursts coalesce. */
  refreshCountsSoon(accountId: string) {
    if (this.countTimers.has(accountId) || !this.folderCache[accountId]) return;
    this.countTimers.set(accountId, setTimeout(async () => {
      this.countTimers.delete(accountId);
      try {
        this.folderCache[accountId] = await api.listFolders(accountId);
      } catch (e) {
        console.error('Failed to refresh folder counts:', e);
      }
    }, 500));
  }

  setActive(folderId: string) {
    this.activeFolder = folderId;
  }

  /** Id of the account's folder with this special use (Inbox, Trash, ...). */
  findSpecial(accountId: string, use: string): Folder | undefined {
    return special(this.getFolders(accountId), use);
  }

  forgetAccount(accountId: string) {
    delete this.folderCache[accountId];
  }

  // ── Prefs internals ────────────────────────────────────────────────────────

  private _savePrefs(): void {
    if (!this.hydrated) return;
    writePref(PREF_FOLDER_PREFS, this._prefs);
  }

  private _getPrefs(accountId: string): AccountFolderPrefs {
    return this._prefs[accountId] ?? { favorites: [], order: [], moreExpanded: false };
  }

  private _setPrefs(accountId: string, prefs: AccountFolderPrefs): void {
    this._prefs[accountId] = prefs;
    this._savePrefs();
  }

  /**
   * Forget folders that no longer exist (deleted, or ids changed when
   * Outlook moved from IMAP to Graph), and seed Inbox / Sent / Drafts as
   * favorites when none remain.
   */
  private _reconcilePrefs(accountId: string, folders: Folder[]): void {
    if (folders.length === 0) return;
    const p = this._getPrefs(accountId);
    const exists = new Set(folders.map(f => f.id));
    let favorites = p.favorites.filter(id => exists.has(id));
    const order = p.order.filter(id => exists.has(id));
    if (favorites.length === 0) {
      const pick = (use: string) => special(folders, use)?.id;
      favorites = ['Inbox', 'Sent', 'Drafts'].map(pick).filter(Boolean) as string[];
    }
    const same = (a: string[], b: string[]) => a.length === b.length && a.every((x, i) => x === b[i]);
    if (same(favorites, p.favorites) && same(order, p.order)) return;
    this._setPrefs(accountId, { ...p, favorites, order });
  }

  // ── Public folder accessors ────────────────────────────────────────────────

  getFolders(accountId: string): Folder[] {
    return this.folderCache[accountId] ?? [];
  }

  /**
   * Every account's favorites (keys) in the order shown in Favorites.  The
   * order is the user's own, independent of account order (which only
   * places favorites the saved order doesn't have yet).
   */
  favoriteKeys = $derived.by((): string[] => {
    const accounts = accountStore.mailAccounts.map(a => a.id);
    const current = accounts.flatMap(id => this._getPrefs(id).favorites.map(f => favoriteKey(id, f)));
    return mergeFavoriteOrder(this._favoriteOrder, current, accounts);
  });

  /** The account's favorites, in Favorites order. */
  getFavorites(accountId: string): Folder[] {
    const all = this.getFolders(accountId);
    return this.favoriteKeys
      .map(parseFavoriteKey)
      .filter(k => k.accountId === accountId)
      .map(k => all.find(f => f.id === k.folderId))
      .filter(Boolean) as Folder[];
  }

  /** Save the Favorites order (keys of every account's favorites). */
  setFavoriteOrder(keys: string[]): void {
    this._favoriteOrder = [...keys];
    if (this.hydrated) writePref(PREF_FAVORITE_ORDER, this._favoriteOrder);
  }

  /** Move a favorite before another (`null`: to the end) in Favorites. */
  moveFavorite(key: string, beforeKey: string | null): void {
    const list = this.favoriteKeys.filter(k => k !== key);
    const at = beforeKey === null ? -1 : list.indexOf(beforeKey);
    list.splice(at === -1 ? list.length : at, 0, key);
    this.setFavoriteOrder(list);
  }

  /** Non-favorite folders in custom order; newly discovered ones at the end. */
  getMore(accountId: string): Folder[] {
    const { favorites, order } = this._getPrefs(accountId);
    const all  = this.getFolders(accountId);
    const favs = new Set(favorites);
    const ordered = order.map(id => all.find(f => f.id === id)).filter(f => f && !favs.has(f.id)) as Folder[];
    const seen = new Set([...favorites, ...order]);
    return [...ordered, ...all.filter(f => !seen.has(f.id))];
  }

  isFavorite(accountId: string, folderId: string): boolean {
    return this._getPrefs(accountId).favorites.includes(folderId);
  }

  /** The folder's icon colour, if the user picked one. */
  getColor(accountId: string, folderId: string): string | null {
    return this._getPrefs(accountId).colors?.[folderId] ?? null;
  }

  setColor(accountId: string, folderId: string, color: string | null): void {
    const p = this._getPrefs(accountId);
    const colors = { ...(p.colors ?? {}) };
    if (color) colors[folderId] = color;
    else delete colors[folderId];
    this._setPrefs(accountId, { ...p, colors });
  }

  /**
   * Move a folder one place up (-1) or down (+1) among its account's
   * favorites, or among its other folders; with `inFavorites`, among all of
   * Favorites.  Returns false at either end.
   */
  moveFolder(accountId: string, folderId: string, by: -1 | 1, inFavorites = false): boolean {
    if (inFavorites) {
      const keys = this.shownFavoriteKeys();
      const key = favoriteKey(accountId, folderId);
      const i = keys.indexOf(key);
      const j = i + by;
      if (i === -1 || j < 0 || j >= keys.length) return false;
      this.moveFavorite(key, by < 0 ? keys[j] : (keys[j + 1] ?? null));
      return true;
    }
    const favorite = this.isFavorite(accountId, folderId);
    const list = (favorite ? this.getFavorites(accountId) : this.getMore(accountId)).map(f => f.id);
    const i = list.indexOf(folderId);
    const j = i + by;
    if (i === -1 || j < 0 || j >= list.length) return false;
    const before = by < 0 ? list[j] : (list[j + 1] ?? null);
    if (favorite) this.reorderFavorites(accountId, folderId, before);
    else this.reorderMore(accountId, folderId, before);
    return true;
  }

  /** Whether `moveFolder` can move it that way. */
  canMoveFolder(accountId: string, folderId: string, by: -1 | 1, inFavorites = false): boolean {
    if (inFavorites) {
      const keys = this.shownFavoriteKeys();
      const i = keys.indexOf(favoriteKey(accountId, folderId));
      return i !== -1 && i + by >= 0 && i + by < keys.length;
    }
    const list = (this.isFavorite(accountId, folderId) ? this.getFavorites(accountId) : this.getMore(accountId));
    const i = list.findIndex(f => f.id === folderId);
    return i !== -1 && i + by >= 0 && i + by < list.length;
  }

  /** Favorites whose folders are loaded (the rows Favorites shows). */
  private shownFavoriteKeys(): string[] {
    return this.favoriteKeys.filter(k => {
      const { accountId, folderId } = parseFavoriteKey(k);
      return this.getFolders(accountId).some(f => f.id === folderId);
    });
  }

  isMoreExpanded(accountId: string): boolean {
    return this._getPrefs(accountId).moreExpanded;
  }

  // ── Mutations ──────────────────────────────────────────────────────────────

  toggleFavorite(accountId: string, folderId: string): void {
    const p = this._getPrefs(accountId);
    if (p.favorites.includes(folderId)) {
      this._setPrefs(accountId, {
        ...p,
        favorites: p.favorites.filter(n => n !== folderId),
        order:     [folderId, ...p.order.filter(n => n !== folderId)],
      });
    } else {
      this._setPrefs(accountId, {
        ...p,
        favorites: [...p.favorites, folderId],
        order:     p.order.filter(n => n !== folderId),
      });
    }
    // Save where it landed (after the account's other favorites), so later
    // moves don't shift it.
    this.setFavoriteOrder(this.favoriteKeys);
  }

  toggleMoreExpanded(accountId: string): void {
    const p = this._getPrefs(accountId);
    this._setPrefs(accountId, { ...p, moreExpanded: !p.moreExpanded });
  }

  /**
   * Carry settings over to folders whose ids changed (an IMAP folder renamed
   * or moved, with its subfolders): favorites, order, colours and the open
   * folder.  Returns the open folder's new id if it was one of them.
   */
  applyIdChanges(accountId: string, changes: FolderIdChange[]): string | null {
    if (changes.length === 0) return null;
    const map = new Map(changes.map(c => [c.from, c.to]));
    const to = (id: string) => map.get(id) ?? id;
    const p = this._getPrefs(accountId);
    const colors = p.colors && Object.fromEntries(Object.entries(p.colors).map(([id, c]) => [to(id), c]));
    this._setPrefs(accountId, { ...p, favorites: p.favorites.map(to), order: p.order.map(to), colors });
    this.setFavoriteOrder(this._favoriteOrder.map(key => {
      const k = parseFavoriteKey(key);
      return k.accountId === accountId ? favoriteKey(accountId, to(k.folderId)) : key;
    }));
    if (!this.unified && accountStore.activeAccountId === accountId && map.has(this.activeFolder)) {
      this.activeFolder = to(this.activeFolder);
      return this.activeFolder;
    }
    return null;
  }

  /**
   * Show a new folder after `afterId` and the folders below it (its parent)
   * among the account's other folders, instead of at the end, and make sure
   * those are shown.
   */
  placeNewFolder(accountId: string, folderId: string, afterId: string | null): void {
    const p = this._getPrefs(accountId);
    const ids = this.getMore(accountId).map(f => f.id).filter(id => id !== folderId);
    let at = ids.length;
    const parent = afterId ? this.getFolders(accountId).find(f => f.id === afterId) : undefined;
    if (parent && ids.includes(parent.id)) {
      const below = `${parent.name}${parent.delimiter ?? '/'}`;
      const names = new Map(this.getFolders(accountId).map(f => [f.id, f.name]));
      at = ids.indexOf(parent.id) + 1;
      while (at < ids.length && (names.get(ids[at]) ?? '').startsWith(below)) at++;
    }
    ids.splice(at, 0, folderId);
    this._setPrefs(accountId, { ...p, order: ids, moreExpanded: true });
  }

  /**
   * Move `fromId` before `insertBeforeId` among the account's favorites
   * (`null` = after its last one).  Moves it in Favorites accordingly.
   */
  reorderFavorites(accountId: string, fromId: string, insertBeforeId: string | null): void {
    const p    = this._getPrefs(accountId);
    const list = p.favorites.filter(n => n !== fromId);
    const idx  = insertBeforeId === null ? list.length : list.indexOf(insertBeforeId);
    list.splice(idx === -1 ? list.length : idx, 0, fromId);
    this._setPrefs(accountId, { ...p, favorites: list });

    const key = favoriteKey(accountId, fromId);
    if (insertBeforeId !== null) {
      this.moveFavorite(key, favoriteKey(accountId, insertBeforeId));
      return;
    }
    const keys = this.favoriteKeys.filter(k => k !== key);
    const last = keys.map(k => parseFavoriteKey(k).accountId).lastIndexOf(accountId);
    this.moveFavorite(key, last === -1 ? null : (keys[last + 1] ?? null));
  }

  /** Move `fromId` before `insertBeforeId` in "more" (`null` = end). */
  reorderMore(accountId: string, fromId: string, insertBeforeId: string | null): void {
    const p   = this._getPrefs(accountId);
    const ids = this.getMore(accountId).map(f => f.id).filter(n => n !== fromId);
    const idx = insertBeforeId === null ? ids.length : ids.indexOf(insertBeforeId);
    ids.splice(idx === -1 ? ids.length : idx, 0, fromId);
    this._setPrefs(accountId, { ...p, order: ids });
  }
}

export const folderStore = new FolderStore();

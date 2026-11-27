import { api, type Folder } from '$lib/api';
import { PREF_FOLDER_PREFS, readPref, writePref } from '$lib/stores/persist';

// ── Types ──────────────────────────────────────────────────────────────────────

/** Sidebar layout per account.  Folder entries are folder ids. */
interface AccountFolderPrefs {
  favorites:    string[];   // ordered favorite folder ids
  order:        string[];   // custom order for non-favorite folders
  moreExpanded: boolean;    // whether the "More" section is open
  /** Whether the account's folders are shown (undefined: not chosen yet). */
  expanded?:    boolean;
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

  /** Load saved sidebar prefs.  Call once after `loadPersistedState()`. */
  hydrate() {
    this._prefs = readPref<AllPrefs>(PREF_FOLDER_PREFS) ?? {};
  }

  // ── Derived ───────────────────────────────────────────────────────────────
  private activeFolderInfo = $derived(
    Object.values(this.folderCache).flat().find(f => f.id === this.activeFolder)
  );

  /** True when the active folder is a Drafts mailbox. */
  isDraftsFolder = $derived(this.activeFolderInfo?.special_use === 'Drafts');

  /** Display name of the active folder (last path segment). */
  activeFolderName = $derived.by(() => {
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
    return this.getFolders(accountId).find(f => f.special_use === use);
  }

  forgetAccount(accountId: string) {
    delete this.folderCache[accountId];
  }

  // ── Prefs internals ────────────────────────────────────────────────────────

  private _savePrefs(): void {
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
      const pick = (use: string) => folders.find(f => f.special_use === use)?.id;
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

  /** Folders marked as favorites, in saved order. */
  getFavorites(accountId: string): Folder[] {
    const { favorites } = this._getPrefs(accountId);
    const all = this.getFolders(accountId);
    return favorites.map(id => all.find(f => f.id === id)).filter(Boolean) as Folder[];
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

  isMoreExpanded(accountId: string): boolean {
    return this._getPrefs(accountId).moreExpanded;
  }

  /** Saved expanded state of an account in the sidebar, if any. */
  isAccountExpanded(accountId: string): boolean | undefined {
    return this._getPrefs(accountId).expanded;
  }

  setAccountExpanded(accountId: string, expanded: boolean): void {
    const p = this._getPrefs(accountId);
    if (p.expanded === expanded) return;
    this._setPrefs(accountId, { ...p, expanded });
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
  }

  toggleMoreExpanded(accountId: string): void {
    const p = this._getPrefs(accountId);
    this._setPrefs(accountId, { ...p, moreExpanded: !p.moreExpanded });
  }

  /** Move `fromId` before `insertBeforeId` in favorites (`null` = end). */
  reorderFavorites(accountId: string, fromId: string, insertBeforeId: string | null): void {
    const p    = this._getPrefs(accountId);
    const list = p.favorites.filter(n => n !== fromId);
    const idx  = insertBeforeId === null ? list.length : list.indexOf(insertBeforeId);
    list.splice(idx === -1 ? list.length : idx, 0, fromId);
    this._setPrefs(accountId, { ...p, favorites: list });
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

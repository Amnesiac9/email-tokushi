import type { Folder } from '$lib/utils/tauri';
import { getFolders } from '$lib/utils/tauri';

// ── Types ──────────────────────────────────────────────────────────────────────

interface AccountFolderPrefs {
  favorites:    string[];   // ordered list of favorited folder names
  order:        string[];   // custom order for non-favorited folders
  moreExpanded: boolean;    // whether the "More" section is open
}

type AllPrefs = Record<string, AccountFolderPrefs>;

// ── localStorage helpers ───────────────────────────────────────────────────────

const PREFS_KEY = 'tokushi-folder-prefs';

function loadPrefsFromStorage(): AllPrefs {
  try {
    const raw = localStorage.getItem(PREFS_KEY);
    return raw ? (JSON.parse(raw) as AllPrefs) : {};
  } catch {
    return {};
  }
}

function savePrefsToStorage(prefs: AllPrefs): void {
  try {
    localStorage.setItem(PREFS_KEY, JSON.stringify(prefs));
  } catch { /* storage unavailable */ }
}

// ── Store ──────────────────────────────────────────────────────────────────────

class FolderStore {
  // ── Active-account state (backward-compat with rest of app) ───────────────
  folders      = $state<Folder[]>([]);
  activeFolder = $state('INBOX');
  loading      = $state(false);
  error        = $state<string | null>(null);

  // ── Per-account folder cache (drives multi-account sidebar) ───────────────
  folderCache        = $state<Record<string, Folder[]>>({});
  folderLoadingCache = $state<Record<string, boolean>>({});

  // ── Per-account sidebar prefs (favorites, ordering, expanded state) ────────
  private _prefs = $state<AllPrefs>(loadPrefsFromStorage());

  // ── Derived ───────────────────────────────────────────────────────────────
  /** True when the currently active folder is the Drafts mailbox. */
  isDraftsFolder = $derived(
    this.activeFolder.toLowerCase().includes('draft') ||
    Object.values(this.folderCache).flat()
      .find(f => f.name === this.activeFolder)
      ?.special_use === 'Drafts'
  );

  // ── Folder loading ─────────────────────────────────────────────────────────

  async load(accountId: string) {
    this.loading = true;
    this.error   = null;
    this.folderLoadingCache[accountId] = true;
    try {
      const loaded = await getFolders(accountId);
      this.folders                    = loaded;
      this.folderCache[accountId]     = loaded;
      this._ensureDefaultFavorites(accountId, loaded);
    } catch (e) {
      this.error = String(e);
      console.error('Failed to load folders:', e);
    } finally {
      this.loading = false;
      this.folderLoadingCache[accountId] = false;
    }
  }

  setActive(folderName: string) {
    this.activeFolder = folderName;
  }

  // ── Prefs internals ────────────────────────────────────────────────────────

  private _savePrefs(): void {
    savePrefsToStorage(this._prefs);
  }

  private _getPrefs(accountId: string): AccountFolderPrefs {
    return this._prefs[accountId] ?? { favorites: [], order: [], moreExpanded: false };
  }

  private _setPrefs(accountId: string, prefs: AccountFolderPrefs): void {
    this._prefs[accountId] = prefs;
    this._savePrefs();
  }

  /**
   * Auto-seed sensible default favorites for an account that has no prefs yet.
   * Uses Inbox first, then Sent, then Drafts (by special_use).
   */
  private _ensureDefaultFavorites(accountId: string, folders: Folder[]): void {
    if (this._getPrefs(accountId).favorites.length > 0) return;
    const pick = (use: string) => folders.find(f => f.special_use === use)?.name;
    const defaults = ['Inbox', 'Sent', 'Drafts']
      .map(pick)
      .filter(Boolean) as string[];
    this._setPrefs(accountId, { favorites: defaults, order: [], moreExpanded: false });
  }

  // ── Public folder accessors ────────────────────────────────────────────────

  /** All folders for an account (from cache, falling back to the active set). */
  getFolders(accountId: string): Folder[] {
    return this.folderCache[accountId] ?? this.folders;
  }

  /** Folders marked as favorites, in saved order. */
  getFavorites(accountId: string): Folder[] {
    const { favorites } = this._getPrefs(accountId);
    const all = this.getFolders(accountId);
    return favorites
      .map(n => all.find(f => f.name === n))
      .filter(Boolean) as Folder[];
  }

  /**
   * Non-favorite folders in custom order.
   * Folders not yet in the order list (newly discovered) appear at the end.
   */
  getMore(accountId: string): Folder[] {
    const { favorites, order } = this._getPrefs(accountId);
    const all  = this.getFolders(accountId);
    const favs = new Set(favorites);

    const ordered = order
      .map(n => all.find(f => f.name === n))
      .filter(f => f && !favs.has(f.name)) as Folder[];

    const seen = new Set([...favorites, ...order]);
    const rest = all.filter(f => !seen.has(f.name));

    return [...ordered, ...rest];
  }

  isFavorite(accountId: string, folderName: string): boolean {
    return this._getPrefs(accountId).favorites.includes(folderName);
  }

  isMoreExpanded(accountId: string): boolean {
    return this._getPrefs(accountId).moreExpanded;
  }

  // ── Mutations ──────────────────────────────────────────────────────────────

  toggleFavorite(accountId: string, folderName: string): void {
    const p = this._getPrefs(accountId);
    if (p.favorites.includes(folderName)) {
      // Unfavorite → move to top of "more"
      this._setPrefs(accountId, {
        ...p,
        favorites: p.favorites.filter(n => n !== folderName),
        order:     [folderName, ...p.order.filter(n => n !== folderName)],
      });
    } else {
      // Favorite → remove from "more" order
      this._setPrefs(accountId, {
        ...p,
        favorites: [...p.favorites, folderName],
        order:     p.order.filter(n => n !== folderName),
      });
    }
  }

  toggleMoreExpanded(accountId: string): void {
    const p = this._getPrefs(accountId);
    this._setPrefs(accountId, { ...p, moreExpanded: !p.moreExpanded });
  }

  /**
   * Move `fromName` to just before `insertBeforeName` in the favorites list.
   * Pass `null` to append at the end.
   */
  reorderFavorites(accountId: string, fromName: string, insertBeforeName: string | null): void {
    const p    = this._getPrefs(accountId);
    const list = p.favorites.filter(n => n !== fromName);
    const idx  = insertBeforeName === null
      ? list.length
      : list.indexOf(insertBeforeName);
    list.splice(idx === -1 ? list.length : idx, 0, fromName);
    this._setPrefs(accountId, { ...p, favorites: list });
  }

  /**
   * Move `fromName` to just before `insertBeforeName` in the "more" list.
   * Pass `null` to append at the end.
   */
  reorderMore(accountId: string, fromName: string, insertBeforeName: string | null): void {
    const p     = this._getPrefs(accountId);
    const names = this.getMore(accountId).map(f => f.name).filter(n => n !== fromName);
    const idx   = insertBeforeName === null
      ? names.length
      : names.indexOf(insertBeforeName);
    names.splice(idx === -1 ? names.length : idx, 0, fromName);
    this._setPrefs(accountId, { ...p, order: names });
  }
}

export const folderStore = new FolderStore();

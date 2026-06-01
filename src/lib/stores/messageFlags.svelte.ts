// ── Per-message flags, pins, and tags ────────────────────────────────────────
// All state is persisted to localStorage (no backend needed).
// Keys:
//   tokushi-msg-flags  →  Record<"accountId/folder/uid", MessageFlags>
//   tokushi-msg-tags   →  Record<accountId, TagStore>

export type FlagState = 'flagged' | 'done' | null;

export interface MessageFlags {
  isPinned:  boolean;
  flagState: FlagState;
  tags:      string[];
}

interface TagStore {
  all:    string[];   // every tag ever created for this account
  recent: string[];   // most recently used (capped at 8)
}

const FLAGS_KEY = 'tokushi-msg-flags';
const TAGS_KEY  = 'tokushi-msg-tags';
const RECENT_CAP = 8;

function makeKey(accountId: string, folder: string, uid: number): string {
  return `${accountId}/${folder}/${uid}`;
}

function emptyFlags(): MessageFlags {
  return { isPinned: false, flagState: null, tags: [] };
}

function loadFlags(): Record<string, MessageFlags> {
  try {
    const raw = localStorage.getItem(FLAGS_KEY);
    return raw ? JSON.parse(raw) : {};
  } catch {
    return {};
  }
}

function loadTagStores(): Record<string, TagStore> {
  try {
    const raw = localStorage.getItem(TAGS_KEY);
    return raw ? JSON.parse(raw) : {};
  } catch {
    return {};
  }
}

class MessageFlagsStore {
  private _flags      = $state<Record<string, MessageFlags>>(loadFlags());
  private _tagStores  = $state<Record<string, TagStore>>(loadTagStores());

  // ── private helpers ───────────────────────────────────────────────────────

  private saveFlags() {
    localStorage.setItem(FLAGS_KEY, JSON.stringify(this._flags));
  }

  private saveTagStores() {
    localStorage.setItem(TAGS_KEY, JSON.stringify(this._tagStores));
  }

  private ensureTagStore(accountId: string): TagStore {
    if (!this._tagStores[accountId]) {
      this._tagStores[accountId] = { all: [], recent: [] };
    }
    return this._tagStores[accountId];
  }

  private getOrEmpty(key: string): MessageFlags {
    return this._flags[key] ?? emptyFlags();
  }

  private set(key: string, flags: MessageFlags) {
    // Remove the entry entirely if it holds no state (keeps localStorage lean)
    if (!flags.isPinned && flags.flagState === null && flags.tags.length === 0) {
      const copy = { ...this._flags };
      delete copy[key];
      this._flags = copy;
    } else {
      this._flags = { ...this._flags, [key]: flags };
    }
    this.saveFlags();
  }

  // ── public read ───────────────────────────────────────────────────────────

  getFlags(accountId: string, folder: string, uid: number): MessageFlags {
    return this.getOrEmpty(makeKey(accountId, folder, uid));
  }

  isPinned(accountId: string, folder: string, uid: number): boolean {
    return this.getOrEmpty(makeKey(accountId, folder, uid)).isPinned;
  }

  getRecentTags(accountId: string): string[] {
    return this._tagStores[accountId]?.recent ?? [];
  }

  getAllTags(accountId: string): string[] {
    return this._tagStores[accountId]?.all ?? [];
  }

  // ── public mutations ──────────────────────────────────────────────────────

  togglePin(accountId: string, folder: string, uid: number) {
    const key   = makeKey(accountId, folder, uid);
    const flags = this.getOrEmpty(key);
    this.set(key, { ...flags, isPinned: !flags.isPinned });
  }

  /** Cycles: null → 'flagged' → 'done' → null */
  cycleFlag(accountId: string, folder: string, uid: number) {
    const key   = makeKey(accountId, folder, uid);
    const flags = this.getOrEmpty(key);
    const next: FlagState =
      flags.flagState === null     ? 'flagged' :
      flags.flagState === 'flagged' ? 'done'   : null;
    this.set(key, { ...flags, flagState: next });
  }

  addTag(accountId: string, folder: string, uid: number, tag: string) {
    const key   = makeKey(accountId, folder, uid);
    const flags = this.getOrEmpty(key);
    if (flags.tags.includes(tag)) return;
    this.set(key, { ...flags, tags: [...flags.tags, tag] });
    this._touchRecent(accountId, tag);
  }

  removeTag(accountId: string, folder: string, uid: number, tag: string) {
    const key   = makeKey(accountId, folder, uid);
    const flags = this.getOrEmpty(key);
    this.set(key, { ...flags, tags: flags.tags.filter(t => t !== tag) });
  }

  toggleTag(accountId: string, folder: string, uid: number, tag: string) {
    const flags = this.getFlags(accountId, folder, uid);
    if (flags.tags.includes(tag)) {
      this.removeTag(accountId, folder, uid, tag);
    } else {
      this.addTag(accountId, folder, uid, tag);
    }
  }

  /** Create a brand-new tag for an account and immediately apply it. */
  createAndAddTag(accountId: string, folder: string, uid: number, name: string) {
    const trimmed = name.trim();
    if (!trimmed) return;
    const store = this.ensureTagStore(accountId);
    if (!store.all.includes(trimmed)) {
      this._tagStores = {
        ...this._tagStores,
        [accountId]: { ...store, all: [...store.all, trimmed] },
      };
      this.saveTagStores();
    }
    this.addTag(accountId, folder, uid, trimmed);
  }

  private _touchRecent(accountId: string, tag: string) {
    const store = this.ensureTagStore(accountId);
    const recent = [tag, ...store.recent.filter(t => t !== tag)].slice(0, RECENT_CAP);
    this._tagStores = {
      ...this._tagStores,
      [accountId]: { ...store, recent },
    };
    this.saveTagStores();
  }
}

export const messageFlagsStore = new MessageFlagsStore();

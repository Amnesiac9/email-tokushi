// ── Per-message flags, pins, and tags ────────────────────────────────────────
// Local state is in localStorage; IMAP flag/pin writes go to the server too.
// Keys:
//   tokushi-msg-flags  →  Record<"accountId/folder/uid", MessageFlags>
//   tokushi-msg-tags   →  Record<accountId, TagStore>

import { setMessageFlagged, setMessagePinned, setMessageCompleted } from '$lib/utils/tauri';

export type FlagState = 'flagged' | 'done' | null;

export interface MessageFlags {
  isPinned:  boolean;
  flagState: FlagState;
  tags:      string[];
}

export interface TagDef {
  name:  string;
  color: string;
}

/** 8 muted colours that read well on the dark theme. */
export const TAG_COLOR_PRESETS: string[] = [
  '#c8a882', // warm beige (accent)
  '#7ba7cc', // cornflower blue
  '#6aa876', // sage green
  '#c99a4b', // amber
  '#d4614e', // coral red
  '#9b7eb8', // muted lavender
  '#7ab8b0', // soft teal
  '#b87a9a', // dusty rose
];

interface TagStore {
  defs:   TagDef[];   // every tag ever created for this account (with color)
  recent: string[];   // most recently used names (capped at 8)
}

const FLAGS_KEY  = 'tokushi-msg-flags';
const TAGS_KEY   = 'tokushi-msg-tags';
const RECENT_CAP = 8;

function makeKey(accountId: string, folder: string, uid: number): string {
  return `${accountId}/${folder}/${uid}`;
}

function emptyFlags(): MessageFlags {
  return { isPinned: false, flagState: null, tags: [] };
}

/** Migrate old {all: string[]} shape → new {defs: TagDef[]} shape. */
function migrateTagStore(raw: Record<string, unknown>): TagStore {
  if (Array.isArray(raw['defs'])) {
    return { defs: raw['defs'] as TagDef[], recent: (raw['recent'] as string[]) ?? [] };
  }
  // old format: { all: string[], recent: string[] }
  const oldAll = Array.isArray(raw['all']) ? (raw['all'] as string[]) : [];
  return {
    defs:   oldAll.map((name, i) => ({ name, color: TAG_COLOR_PRESETS[i % TAG_COLOR_PRESETS.length] })),
    recent: (raw['recent'] as string[]) ?? [],
  };
}

function loadFlags(): Record<string, MessageFlags> {
  try {
    const raw = localStorage.getItem(FLAGS_KEY);
    return raw ? (JSON.parse(raw) as Record<string, MessageFlags>) : {};
  } catch {
    return {};
  }
}

function loadTagStores(): Record<string, TagStore> {
  try {
    const raw = localStorage.getItem(TAGS_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as Record<string, Record<string, unknown>>;
    const result: Record<string, TagStore> = {};
    for (const [aid, store] of Object.entries(parsed)) {
      result[aid] = migrateTagStore(store);
    }
    return result;
  } catch {
    return {};
  }
}

class MessageFlagsStore {
  private _flags     = $state<Record<string, MessageFlags>>(loadFlags());
  private _tagStores = $state<Record<string, TagStore>>(loadTagStores());

  // ── private helpers ───────────────────────────────────────────────────────

  private saveFlags() {
    localStorage.setItem(FLAGS_KEY, JSON.stringify(this._flags));
  }

  private saveTagStores() {
    localStorage.setItem(TAGS_KEY, JSON.stringify(this._tagStores));
  }

  private ensureTagStore(accountId: string): TagStore {
    if (!this._tagStores[accountId]) {
      this._tagStores[accountId] = { defs: [], recent: [] };
    }
    return this._tagStores[accountId];
  }

  private getOrEmpty(key: string): MessageFlags {
    return this._flags[key] ?? emptyFlags();
  }

  private set(key: string, flags: MessageFlags) {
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

  /** Tag names only — for filtering/searching in the popover. */
  getAllTags(accountId: string): string[] {
    return (this._tagStores[accountId]?.defs ?? []).map(d => d.name);
  }

  /** Full tag definitions including color. */
  getTagDefs(accountId: string): TagDef[] {
    return this._tagStores[accountId]?.defs ?? [];
  }

  /** Returns the color stored for a tag, or the first preset as fallback. */
  getTagColor(accountId: string, name: string): string {
    const def = (this._tagStores[accountId]?.defs ?? []).find(d => d.name === name);
    return def?.color ?? TAG_COLOR_PRESETS[0];
  }

  getRecentTags(accountId: string): string[] {
    return this._tagStores[accountId]?.recent ?? [];
  }

  // ── public mutations ──────────────────────────────────────────────────────

  togglePin(accountId: string, folder: string, uid: number) {
    const key     = makeKey(accountId, folder, uid);
    const flags   = this.getOrEmpty(key);
    const newVal  = !flags.isPinned;
    this.set(key, { ...flags, isPinned: newVal });
    // Fire-and-forget IMAP write; errors are logged, not surfaced
    setMessagePinned(accountId, folder, uid, newVal).catch(e =>
      console.error('[messageFlags] IMAP pin failed:', e)
    );
  }

  /** Cycles: null → 'flagged' → 'done' → null
   *
   * IMAP write-back for each transition (Exchange Online only, but the app
   * is Outlook-only so this always applies):
   *   null     → flagged  : add \Flagged
   *   flagged  → done     : remove \Flagged + add $FollowUpComplete (one command)
   *   done     → null     : remove $FollowUpComplete
   */
  cycleFlag(accountId: string, folder: string, uid: number) {
    const key   = makeKey(accountId, folder, uid);
    const flags = this.getOrEmpty(key);
    const next: FlagState =
      flags.flagState === null      ? 'flagged' :
      flags.flagState === 'flagged' ? 'done'    : null;
    this.set(key, { ...flags, flagState: next });

    if (next === 'flagged') {
      // null → flagged: set \Flagged
      setMessageFlagged(accountId, folder, uid, true).catch(e =>
        console.error('[messageFlags] IMAP \Flagged failed:', e)
      );
    } else if (next === 'done') {
      // flagged → done: remove \Flagged + add $FollowUpComplete atomically
      setMessageCompleted(accountId, folder, uid, true).catch(e =>
        console.error('[messageFlags] IMAP $FollowUpComplete failed:', e)
      );
    } else {
      // done → null OR flagged → null (shouldn't happen directly but handle it)
      if (flags.flagState === 'done') {
        setMessageCompleted(accountId, folder, uid, false).catch(e =>
          console.error('[messageFlags] IMAP $FollowUpComplete remove failed:', e)
        );
      } else {
        setMessageFlagged(accountId, folder, uid, false).catch(e =>
          console.error('[messageFlags] IMAP \Flagged remove failed:', e)
        );
      }
    }
  }

  /**
   * Called by the messages store after an IMAP refresh.
   * IMAP is authoritative for all three server-side states:
   *
   *  - $FollowUpComplete → always maps to 'done'; takes precedence over \Flagged
   *  - \Flagged (without $FollowUpComplete) → maps to 'flagged'
   *  - neither → maps to null
   *  - $Pinned → always wins; replaces local pin state
   *
   * This means 'done' is no longer local-only — Exchange Online can clear it
   * (e.g. if the user unflagged in Outlook on another device).
   */
  syncFromImap(
    accountId: string, folder: string, uid: number,
    isFlagged: boolean, isPinnedImap: boolean, isCompleted: boolean,
  ) {
    const key   = makeKey(accountId, folder, uid);
    const flags = this.getOrEmpty(key);
    let changed = false;
    let next    = { ...flags };

    // Determine the authoritative flag state from IMAP
    const serverState: FlagState =
      isCompleted ? 'done'    :
      isFlagged   ? 'flagged' : null;

    if (serverState !== flags.flagState) {
      next = { ...next, flagState: serverState };
      changed = true;
    }

    // Pin state: IMAP always wins
    if (isPinnedImap !== flags.isPinned) {
      next = { ...next, isPinned: isPinnedImap };
      changed = true;
    }

    if (changed) this.set(key, next);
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

  /** Create a brand-new tag (with color) and immediately apply it. */
  createAndAddTag(accountId: string, folder: string, uid: number, name: string, color: string) {
    const trimmed = name.trim();
    if (!trimmed) return;
    const store = this.ensureTagStore(accountId);
    if (!store.defs.some(d => d.name === trimmed)) {
      this._tagStores = {
        ...this._tagStores,
        [accountId]: { ...store, defs: [...store.defs, { name: trimmed, color }] },
      };
      this.saveTagStores();
    }
    this.addTag(accountId, folder, uid, trimmed);
  }

  private _touchRecent(accountId: string, tag: string) {
    const store  = this.ensureTagStore(accountId);
    const recent = [tag, ...store.recent.filter(t => t !== tag)].slice(0, RECENT_CAP);
    this._tagStores = {
      ...this._tagStores,
      [accountId]: { ...store, recent },
    };
    this.saveTagStores();
  }
}

export const messageFlagsStore = new MessageFlagsStore();

// ── Per-message flags, pins, and tags ────────────────────────────────────────
// Flag / pin state mirrors the server: it's seeded from every message list
// the UI loads (from the local cache) and changes are written to the server.
// Tags are local-only, persisted in SQLite (`message_tags`), as are tag
// definitions (`tag_defs` pref).  Everything is keyed by local message id.

import { api, type MessageSummary } from '$lib/api';
import { PREF_TAG_DEFS, initialMessageTags, readPref, writeMessageTags, writePref } from '$lib/stores/persist';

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
  defs:   TagDef[];   // every tag created for this account (with colour)
  recent: string[];   // most recently used names (capped)
}

const RECENT_CAP = 8;

function emptyFlags(): MessageFlags {
  return { isPinned: false, flagState: null, tags: [] };
}

/** Migrate old {all: string[]} shape → {defs: TagDef[]}. */
function migrateTagStore(raw: Record<string, unknown>): TagStore {
  if (Array.isArray(raw['defs'])) {
    return { defs: raw['defs'] as TagDef[], recent: (raw['recent'] as string[]) ?? [] };
  }
  const oldAll = Array.isArray(raw['all']) ? (raw['all'] as string[]) : [];
  return {
    defs:   oldAll.map((name, i) => ({ name, color: TAG_COLOR_PRESETS[i % TAG_COLOR_PRESETS.length] })),
    recent: (raw['recent'] as string[]) ?? [],
  };
}

function loadTagStores(): Record<string, TagStore> {
  const stored = readPref<Record<string, Record<string, unknown>>>(PREF_TAG_DEFS) ?? {};
  const result: Record<string, TagStore> = {};
  for (const [aid, store] of Object.entries(stored)) result[aid] = migrateTagStore(store);
  return result;
}

function logError(what: string) {
  return (e: unknown) => console.error(`[messageFlags] ${what} failed:`, e);
}

class MessageFlagsStore {
  private _flags     = $state<Record<number, MessageFlags>>({});
  private _tagStores = $state<Record<string, TagStore>>({});

  /** Load saved tags.  Call once after `loadPersistedState()`. */
  hydrate() {
    const flags: Record<number, MessageFlags> = {};
    for (const row of initialMessageTags()) {
      flags[row.message_id] = { ...emptyFlags(), tags: [...row.tags] };
    }
    this._flags     = flags;
    this._tagStores = loadTagStores();
  }

  // ── private helpers ───────────────────────────────────────────────────────

  private saveTagStores() {
    writePref(PREF_TAG_DEFS, this._tagStores);
  }

  private ensureTagStore(accountId: string): TagStore {
    if (!this._tagStores[accountId]) this._tagStores[accountId] = { defs: [], recent: [] };
    return this._tagStores[accountId];
  }

  private set(id: number, flags: MessageFlags) {
    if (!flags.isPinned && flags.flagState === null && flags.tags.length === 0) {
      const copy = { ...this._flags };
      delete copy[id];
      this._flags = copy;
    } else {
      this._flags = { ...this._flags, [id]: flags };
    }
  }

  private setTags(id: number, tags: string[]) {
    this.set(id, { ...this.getFlags(id), tags });
    writeMessageTags(id, tags);
  }

  // ── public read ───────────────────────────────────────────────────────────

  getFlags(id: number): MessageFlags {
    return this._flags[id] ?? emptyFlags();
  }

  isPinned(id: number): boolean {
    return this.getFlags(id).isPinned;
  }

  getAllTags(accountId: string): string[] {
    return (this._tagStores[accountId]?.defs ?? []).map(d => d.name);
  }

  getTagDefs(accountId: string): TagDef[] {
    return this._tagStores[accountId]?.defs ?? [];
  }

  getTagColor(accountId: string, name: string): string {
    const def = (this._tagStores[accountId]?.defs ?? []).find(d => d.name === name);
    return def?.color ?? TAG_COLOR_PRESETS[0];
  }

  getRecentTags(accountId: string): string[] {
    return this._tagStores[accountId]?.recent ?? [];
  }

  // ── public mutations ──────────────────────────────────────────────────────

  togglePin(id: number) {
    const flags = this.getFlags(id);
    const pinned = !flags.isPinned;
    this.set(id, { ...flags, isPinned: pinned });
    api.setMessagePinned(id, pinned).catch(logError('pin'));
  }

  /** Cycles: none → flagged → done → none (Outlook follow-up semantics). */
  cycleFlag(id: number) {
    const flags = this.getFlags(id);
    const next: FlagState =
      flags.flagState === null      ? 'flagged' :
      flags.flagState === 'flagged' ? 'done'    : null;
    this.set(id, { ...flags, flagState: next });

    if (next === 'flagged') {
      api.setMessageFlagged(id, true).catch(logError('flag'));
    } else if (next === 'done') {
      // Completing also clears the flag on the server.
      api.setMessageCompleted(id, true).catch(logError('complete'));
    } else if (flags.flagState === 'done') {
      api.setMessageCompleted(id, false).catch(logError('un-complete'));
    } else {
      api.setMessageFlagged(id, false).catch(logError('unflag'));
    }
  }

  /** Take the server's flag/pin state for messages just loaded from the cache. */
  syncFromServer(messages: MessageSummary[]) {
    for (const m of messages) {
      const flags = this.getFlags(m.id);
      const flagState: FlagState = m.is_completed ? 'done' : m.is_flagged ? 'flagged' : null;
      if (flags.flagState !== flagState || flags.isPinned !== m.is_pinned) {
        this.set(m.id, { ...flags, flagState, isPinned: m.is_pinned });
      }
    }
  }

  addTag(accountId: string, id: number, tag: string) {
    const flags = this.getFlags(id);
    if (flags.tags.includes(tag)) return;
    this.setTags(id, [...flags.tags, tag]);
    this._touchRecent(accountId, tag);
  }

  removeTag(id: number, tag: string) {
    this.setTags(id, this.getFlags(id).tags.filter(t => t !== tag));
  }

  toggleTag(accountId: string, id: number, tag: string) {
    if (this.getFlags(id).tags.includes(tag)) this.removeTag(id, tag);
    else this.addTag(accountId, id, tag);
  }

  /** Create a new tag (with colour) and apply it. */
  createAndAddTag(accountId: string, id: number, name: string, color: string) {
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
    this.addTag(accountId, id, trimmed);
  }

  private _touchRecent(accountId: string, tag: string) {
    const store  = this.ensureTagStore(accountId);
    const recent = [tag, ...store.recent.filter(t => t !== tag)].slice(0, RECENT_CAP);
    this._tagStores = { ...this._tagStores, [accountId]: { ...store, recent } };
    this.saveTagStores();
  }
}

export const messageFlagsStore = new MessageFlagsStore();

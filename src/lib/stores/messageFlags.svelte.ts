// ── Per-message flags, pins, and tags ────────────────────────────────────────
// Flag, pin and tag state mirrors the server: it's seeded from every message
// list the UI loads (from the local cache) and changes are written back.
// Tags are Outlook categories for Graph accounts and local-only otherwise
// (SQLite `message_tags`).  Tag definitions (name + colour) live in the
// `tag_defs` pref, merged with the server's list when there is one.
// Everything is keyed by local message id.

import { api, type MessageSummary, type TagDefinition } from '$lib/api';
import { PREF_TAG_DEFS, initialMessageTags, readPref, writeMessageTags, writePref } from '$lib/stores/persist';
import { AUTO_TAG_COLORS, DEFAULT_TAG_COLOR } from '$lib/tagColors';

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
    defs:   oldAll.map((name, i) => ({ name, color: AUTO_TAG_COLORS[i % AUTO_TAG_COLORS.length] })),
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

function sameList(a: string[], b: string[]): boolean {
  return a.length === b.length && a.every((x, i) => x === b[i]);
}

class MessageFlagsStore {
  private _flags     = $state<Record<number, MessageFlags>>({});
  private _tagStores = $state<Record<string, TagStore>>({});
  /** Messages with a tag write in flight; list reads don't override them. */
  private pendingTagWrites = new Map<number, number>();

  /** Load saved tags.  Call once after `loadPersistedState()`. */
  /** Tag lists are loaded into this instance (see `settingsStore`): only then are they saved. */
  private hydrated = false;

  hydrate() {
    this.hydrated = true;
    const flags: Record<number, MessageFlags> = {};
    for (const row of initialMessageTags()) {
      flags[row.message_id] = { ...emptyFlags(), tags: [...row.tags] };
    }
    this._flags     = flags;
    this._tagStores = loadTagStores();
  }

  // ── private helpers ───────────────────────────────────────────────────────

  private saveTagStores() {
    if (!this.hydrated) return;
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
    this.pendingTagWrites.set(id, (this.pendingTagWrites.get(id) ?? 0) + 1);
    writeMessageTags(id, tags).finally(() => {
      const n = (this.pendingTagWrites.get(id) ?? 1) - 1;
      if (n > 0) this.pendingTagWrites.set(id, n);
      else this.pendingTagWrites.delete(id);
    });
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
    return def?.color ?? DEFAULT_TAG_COLOR;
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

  /** Set the follow-up state directly (context menu). */
  setFlagState(id: number, next: FlagState) {
    const flags = this.getFlags(id);
    if (flags.flagState === next) return;
    this.set(id, { ...flags, flagState: next });
    if (next === 'flagged') {
      if (flags.flagState === 'done') api.setMessageCompleted(id, false).catch(logError('un-complete'));
      api.setMessageFlagged(id, true).catch(logError('flag'));
    } else if (next === 'done') {
      api.setMessageCompleted(id, true).catch(logError('complete'));
    } else if (flags.flagState === 'done') {
      api.setMessageCompleted(id, false).catch(logError('un-complete'));
    } else {
      api.setMessageFlagged(id, false).catch(logError('unflag'));
    }
  }

  /** Take the cached (server) flag, pin and tag state for messages just loaded. */
  syncFromServer(messages: MessageSummary[]) {
    const newTags = new Map<string, Set<string>>();
    for (const m of messages) {
      const flags = this.getFlags(m.id);
      const flagState: FlagState = m.is_completed ? 'done' : m.is_flagged ? 'flagged' : null;
      const tags = this.pendingTagWrites.has(m.id) ? flags.tags : m.tags;
      if (flags.flagState !== flagState || flags.isPinned !== m.is_pinned || !sameList(flags.tags, tags)) {
        this.set(m.id, { ...flags, flagState, isPinned: m.is_pinned, tags: [...tags] });
      }
      for (const t of m.tags) {
        if (!this.getTagDefs(m.account_id).some(d => d.name === t)) {
          if (!newTags.has(m.account_id)) newTags.set(m.account_id, new Set());
          newTags.get(m.account_id)!.add(t);
        }
      }
    }
    // Tags first seen on a message (e.g. a category added in Outlook).
    for (const [accountId, names] of newTags) {
      this.mergeDefs(accountId, [...names].map(name => ({ name, color: null })));
    }
  }

  /** Merge the server's tag list (Outlook categories): its colours win. */
  async loadServerTagDefs(accountId: string) {
    try {
      const defs = await api.listTagDefinitions(accountId);
      if (defs.length) this.mergeDefs(accountId, defs, true);
    } catch (e) {
      logError('load tag list')(e);
    }
  }

  private mergeDefs(accountId: string, incoming: TagDefinition[], serverColors = false) {
    const store = this.ensureTagStore(accountId);
    const defs = [...store.defs];
    let changed = false;
    for (const { name, color } of incoming) {
      const i = defs.findIndex(d => d.name === name);
      if (i === -1) {
        defs.push({ name, color: color ?? AUTO_TAG_COLORS[defs.length % AUTO_TAG_COLORS.length] });
        changed = true;
      } else if (serverColors && color && defs[i].color !== color) {
        defs[i] = { name, color };
        changed = true;
      }
    }
    if (!changed) return;
    this._tagStores = { ...this._tagStores, [accountId]: { ...store, defs } };
    this.saveTagStores();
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
      // Outlook: also add it to the account's categories (best effort).
      api.createTagDefinition(accountId, { name: trimmed, color }).catch(logError('create tag'));
    }
    this.addTag(accountId, id, trimmed);
  }

  /** Change a tag's colour (for an Outlook account, its category's colour everywhere). */
  setTagColor(accountId: string, name: string, color: string) {
    const store = this._tagStores[accountId];
    const i = store?.defs.findIndex(d => d.name === name) ?? -1;
    if (!store || i === -1 || store.defs[i].color === color) return;
    const defs = [...store.defs];
    defs[i] = { name, color };
    this._tagStores = { ...this._tagStores, [accountId]: { ...store, defs } };
    this.saveTagStores();
    api.updateTagDefinition(accountId, { name, color }).catch(logError('change tag colour'));
  }

  private _touchRecent(accountId: string, tag: string) {
    const store  = this.ensureTagStore(accountId);
    const recent = [tag, ...store.recent.filter(t => t !== tag)].slice(0, RECENT_CAP);
    this._tagStores = { ...this._tagStores, [accountId]: { ...store, recent } };
    this.saveTagStores();
  }
}

export const messageFlagsStore = new MessageFlagsStore();

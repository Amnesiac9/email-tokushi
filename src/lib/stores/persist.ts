// ── App-state persistence (SQLite via the backend) ───────────────────────────
//
// Preferences and local tags live in the app database, not the webview's
// localStorage.  Everything is loaded once at startup (before the UI mounts)
// so stores can read synchronously; writes go to the backend in order.

import { api, type MessageTags, type Value } from '$lib/api';

export const PREF_SETTINGS     = 'settings';
export const PREF_FOLDER_PREFS = 'folder_prefs';
export const PREF_TAG_DEFS     = 'tag_defs';
export const PREF_ACCOUNT_ORDER = 'account_order';
export const PREF_LIST_PREFS   = 'list_prefs';
export const PREF_FAVORITE_ORDER = 'favorite_order';
export const PREF_RECENT_EMOJI = 'recent_emoji';
export const PREF_RECENT_SEARCHES = 'recent_searches';
export const PREF_SETTLED_SUGGESTIONS = 'settled_suggestions';

let prefs: Record<string, unknown> = {};
let messageTags: MessageTags[] = [];

// Serialise writes so a later value can never be overwritten by an earlier one.
let writeChain: Promise<void> = Promise.resolve();
function enqueue(write: () => Promise<void>): Promise<void> {
  writeChain = writeChain.then(write).catch(e => console.error('[persist] write failed:', e));
  return writeChain;
}

/** Plain JSON copy (strips Svelte `$state` proxies). */
function plain<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

export function readPref<T>(key: string): T | undefined {
  return prefs[key] as T | undefined;
}

/**
 * Set once preferences have loaded.  Until then nothing is written: stores
 * hold defaults, and saving them would replace the user's saved data.
 */
let loaded = false;

export function writePref(key: string, value: unknown) {
  if (!loaded) {
    console.error(`[persist] not saving "${key}": preferences weren't loaded`);
    return;
  }
  const copy = plain(value);
  prefs[key] = copy;
  enqueue(() => api.setPref(key, copy as Value).then(() => undefined));
}

export function initialMessageTags(): MessageTags[] {
  return messageTags;
}

/** Resolves once written (locally, and on the server for Graph accounts). */
export function writeMessageTags(messageId: number, tags: string[]): Promise<void> {
  const copy = [...tags];
  return enqueue(() => api.setMessageTags(messageId, copy).then(() => undefined));
}

/** Load everything from the backend, importing any legacy localStorage data. */
export async function loadPersistedState(): Promise<void> {
  try {
    [prefs, messageTags] = await Promise.all([api.getAllPrefs(), api.listMessageTags()]);
  } catch (e) {
    console.error('[persist] failed to load preferences; using defaults (changes won\'t be saved)', e);
    return;
  }
  loaded = true;
  await importLegacyLocalStorage();
}

// ── One-time import from localStorage ────────────────────────────────────────

const LEGACY_KEYS = {
  settings:       'tokushi_settings',
  defaultAccount: 'tokushi_default_account',
  folderPrefs:    'tokushi-folder-prefs',
  msgFlags:       'tokushi-msg-flags',
  tagDefs:        'tokushi-msg-tags',
} as const;

async function importLegacyLocalStorage() {
  let ls: Storage;
  try {
    ls = window.localStorage;
    if (!Object.values(LEGACY_KEYS).some(k => ls.getItem(k) !== null)) return;
  } catch {
    return;
  }

  const parse = (key: string): unknown => {
    try {
      const raw = ls.getItem(key);
      return raw ? JSON.parse(raw) : undefined;
    } catch {
      return undefined;
    }
  };

  const writes: Promise<void>[] = [];
  const importPref = (key: string, value: unknown) => {
    if (value === undefined || key in prefs) return;
    prefs[key] = value;
    writes.push(api.setPref(key, value as Value).then(() => undefined));
  };

  const legacyDefault = ls.getItem(LEGACY_KEYS.defaultAccount);
  importPref(
    PREF_SETTINGS,
    parse(LEGACY_KEYS.settings) ?? (legacyDefault ? { defaultAccountId: legacyDefault } : undefined),
  );
  importPref(PREF_FOLDER_PREFS, parse(LEGACY_KEYS.folderPrefs));
  importPref(PREF_TAG_DEFS, parse(LEGACY_KEYS.tagDefs));

  // Per-message tags in localStorage were keyed by IMAP UID and can't be
  // mapped to message ids here; versions that wrote them already imported
  // them into the database, so they're dropped.

  const results = await Promise.allSettled(writes);
  const failed = results.filter(r => r.status === 'rejected');
  if (failed.length > 0) {
    // Typically tags for accounts that no longer exist.
    console.warn(`[persist] ${failed.length} legacy item(s) could not be imported`, failed);
  }
  for (const key of Object.values(LEGACY_KEYS)) ls.removeItem(key);
}

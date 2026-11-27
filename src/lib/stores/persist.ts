// ── App-state persistence (SQLite via the backend) ───────────────────────────
//
// Preferences and local tags live in the app database, not the webview's
// localStorage.  Everything is loaded once at startup (before the UI mounts)
// so stores can read synchronously; writes go to the backend in order.

import {
  getAllPrefs,
  listMessageTags,
  setMessageTags,
  setPref,
  type MessageTagsRow,
} from '$lib/utils/tauri';

export const PREF_SETTINGS     = 'settings';
export const PREF_FOLDER_PREFS = 'folder_prefs';
export const PREF_TAG_DEFS     = 'tag_defs';

let prefs: Record<string, unknown> = {};
let messageTags: MessageTagsRow[] = [];

// Serialise writes so a later value can never be overwritten by an earlier one.
let writeChain: Promise<void> = Promise.resolve();
function enqueue(write: () => Promise<void>) {
  writeChain = writeChain.then(write).catch(e => console.error('[persist] write failed:', e));
}

/** Plain JSON copy (strips Svelte `$state` proxies). */
function plain<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

export function readPref<T>(key: string): T | undefined {
  return prefs[key] as T | undefined;
}

export function writePref(key: string, value: unknown) {
  const copy = plain(value);
  prefs[key] = copy;
  enqueue(() => setPref(key, copy));
}

export function initialMessageTags(): MessageTagsRow[] {
  return messageTags;
}

export function writeMessageTags(accountId: string, folder: string, uid: number, tags: string[]) {
  const copy = [...tags];
  enqueue(() => setMessageTags(accountId, folder, uid, copy));
}

/** Load everything from the backend, importing any legacy localStorage data. */
export async function loadPersistedState(): Promise<void> {
  try {
    [prefs, messageTags] = await Promise.all([getAllPrefs(), listMessageTags()]);
  } catch (e) {
    console.error('[persist] failed to load preferences; using defaults', e);
    return;
  }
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
    writes.push(setPref(key, value));
  };

  const legacyDefault = ls.getItem(LEGACY_KEYS.defaultAccount);
  importPref(
    PREF_SETTINGS,
    parse(LEGACY_KEYS.settings) ?? (legacyDefault ? { defaultAccountId: legacyDefault } : undefined),
  );
  importPref(PREF_FOLDER_PREFS, parse(LEGACY_KEYS.folderPrefs));
  importPref(PREF_TAG_DEFS, parse(LEGACY_KEYS.tagDefs));

  // Per-message tags were keyed "accountId/folder/uid" (folder may contain '/').
  // Flag/pin state is not imported: the server is authoritative for those.
  if (messageTags.length === 0) {
    const flags = (parse(LEGACY_KEYS.msgFlags) ?? {}) as Record<string, { tags?: string[] }>;
    for (const [key, entry] of Object.entries(flags)) {
      if (!entry?.tags?.length) continue;
      const first = key.indexOf('/');
      const last  = key.lastIndexOf('/');
      const uid   = Number(key.slice(last + 1));
      if (first < 0 || last <= first || !Number.isInteger(uid)) continue;
      const row = {
        account_id:  key.slice(0, first),
        folder_name: key.slice(first + 1, last),
        uid,
        tags:        entry.tags,
      };
      messageTags.push(row);
      writes.push(setMessageTags(row.account_id, row.folder_name, row.uid, row.tags));
    }
  }

  const results = await Promise.allSettled(writes);
  const failed = results.filter(r => r.status === 'rejected');
  if (failed.length > 0) {
    // Typically tags for accounts that no longer exist.
    console.warn(`[persist] ${failed.length} legacy item(s) could not be imported`, failed);
  }
  for (const key of Object.values(LEGACY_KEYS)) ls.removeItem(key);
}

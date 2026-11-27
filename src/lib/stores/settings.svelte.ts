import { MediaQuery } from 'svelte/reactivity';
import type { MessageSort } from '$lib/api';
import { PREF_SETTINGS, readPref, writePref } from '$lib/stores/persist';

/** App colour theme: follow the OS, or force light / dark. */
export type AppTheme = 'system' | 'light' | 'dark';

/** How email bodies are rendered: match the app theme, or force light / dark. */
export type EmailTheme = 'app' | 'light' | 'dark';

// On Linux, tao copies the desktop portal's color-scheme into GTK, which
// WebKitGTK reports here (live changes included).
const systemDark = new MediaQuery('(prefers-color-scheme: dark)');

export interface GeneralSettings {
  markReadAfter:         number;   // seconds; 0 = instantly, -1 = never
  previewLines:          number;   // 1 | 2 | 3
  defaultFormat:         'html' | 'plaintext';
  replyFormat:           'same' | 'html';
  autoSaveInterval:      number;   // seconds
  notificationsEnabled:  boolean;
  notificationPreview:   'full' | 'subject' | 'count';
  compactList:           boolean;
  dateFormat:            'relative' | 'absolute';
  appTheme:              AppTheme;
  emailTheme:            EmailTheme;
  listSort:              MessageSort;
}

export interface AccountSettings {
  signature:     string;           // HTML
  signatureMode: 'new' | 'all';
}

interface StorageShape {
  defaultAccountId: string | null;
  general:          GeneralSettings;
  accounts:         Record<string, AccountSettings>;
}

const DEFAULTS: StorageShape = {
  defaultAccountId: null,
  general: {
    markReadAfter:        0,  // 0 = instantly, >0 = seconds delay, -1 = never
    previewLines:         2,
    defaultFormat:        'html',
    replyFormat:          'same',
    autoSaveInterval:     30,
    notificationsEnabled: false,
    notificationPreview:  'full',
    compactList:          false,
    dateFormat:           'relative',
    appTheme:             'system',
    emailTheme:           'app',
    listSort:             'newest',
  },
  accounts: {},
};

function load(): StorageShape {
  const stored = readPref<Partial<StorageShape>>(PREF_SETTINGS);
  const general = { ...DEFAULTS.general, ...(stored?.general ?? {}) };
  // Briefly saved as 'system' before the app had its own theme.
  if ((general.emailTheme as string) === 'system') general.emailTheme = 'app';
  return {
    defaultAccountId: stored?.defaultAccountId ?? null,
    general,
    accounts:         stored?.accounts ?? {},
  };
}

class SettingsStore {
  defaultAccountId = $state<string | null>(null);
  general          = $state<GeneralSettings>({ ...DEFAULTS.general });
  private _accounts = $state<Record<string, AccountSettings>>({});

  /** Load saved settings.  Call once after `loadPersistedState()`. */
  hydrate() {
    const data = load();
    this.defaultAccountId = data.defaultAccountId;
    this.general          = data.general;
    this._accounts        = data.accounts;
  }

  /** Default to the first account if none has been chosen yet. */
  init(firstAccountId: string) {
    if (this.defaultAccountId) return;
    this.defaultAccountId = firstAccountId;
    this._save();
  }

  // ── Default account ────────────────────────────────────────────────────────

  setDefaultAccount(id: string) {
    this.defaultAccountId = id;
    this._save();
  }

  // ── General settings ───────────────────────────────────────────────────────

  setGeneral(patch: Partial<GeneralSettings>) {
    Object.assign(this.general, patch);
    this._save();
  }

  /** Whether the app renders dark, resolving 'system' against the OS. */
  get appDark(): boolean {
    const theme = this.general.appTheme;
    return theme === 'system' ? systemDark.current : theme === 'dark';
  }

  /** Whether email bodies render dark. */
  get emailDark(): boolean {
    const theme = this.general.emailTheme;
    return theme === 'app' ? this.appDark : theme === 'dark';
  }

  // ── Per-account settings ───────────────────────────────────────────────────

  getAccountSettings(id: string): AccountSettings {
    return this._accounts[id] ?? { signature: '', signatureMode: 'new' };
  }

  setAccountSettings(id: string, patch: Partial<AccountSettings>) {
    const current = this.getAccountSettings(id);
    this._accounts[id] = { ...current, ...patch };
    this._save();
  }

  // ── Persistence ────────────────────────────────────────────────────────────

  private _save() {
    const data: StorageShape = {
      defaultAccountId: this.defaultAccountId,
      general:          this.general,
      accounts:         this._accounts,
    };
    writePref(PREF_SETTINGS, data);
  }
}

export const settingsStore = new SettingsStore();

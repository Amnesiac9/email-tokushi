const STORAGE_KEY = 'tokushi_settings';
const LEGACY_KEY  = 'tokushi_default_account';

export interface GeneralSettings {
  markReadAfter:         number;   // seconds; 0 = never
  previewLines:          number;   // 1 | 2 | 3
  defaultFormat:         'html' | 'plaintext';
  replyFormat:           'same' | 'html';
  autoSaveInterval:      number;   // seconds
  notificationsEnabled:  boolean;
  notificationPreview:   'full' | 'subject' | 'count';
  compactList:           boolean;
  dateFormat:            'relative' | 'absolute';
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
  },
  accounts: {},
};

function load(): StorageShape {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<StorageShape>;
      return {
        defaultAccountId: parsed.defaultAccountId ?? null,
        general: { ...DEFAULTS.general, ...(parsed.general ?? {}) },
        accounts: parsed.accounts ?? {},
      };
    }
  } catch {
    // corrupt storage — reset
  }

  // Migrate from legacy key
  const legacy = localStorage.getItem(LEGACY_KEY);
  if (legacy) {
    localStorage.removeItem(LEGACY_KEY);
    return { ...DEFAULTS, defaultAccountId: legacy };
  }

  return { ...DEFAULTS };
}

class SettingsStore {
  defaultAccountId = $state<string | null>(null);
  general          = $state<GeneralSettings>({ ...DEFAULTS.general });
  private _accounts = $state<Record<string, AccountSettings>>({});

  init(firstAccountId: string) {
    const data = load();
    this.defaultAccountId = data.defaultAccountId ?? firstAccountId;
    this.general          = data.general;
    this._accounts        = data.accounts;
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
    localStorage.setItem(STORAGE_KEY, JSON.stringify(data));
  }
}

export const settingsStore = new SettingsStore();

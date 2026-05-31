const STORAGE_KEY = 'tokushi_default_account';

class SettingsStore {
  defaultAccountId = $state<string | null>(null);

  init(firstAccountId: string) {
    const stored = localStorage.getItem(STORAGE_KEY);
    this.defaultAccountId = stored ?? firstAccountId;
    if (!stored) localStorage.setItem(STORAGE_KEY, firstAccountId);
  }

  setDefaultAccount(id: string) {
    this.defaultAccountId = id;
    localStorage.setItem(STORAGE_KEY, id);
  }
}

export const settingsStore = new SettingsStore();

import { listen } from '@tauri-apps/api/event';
import {
  getSyncSettings,
  getSyncStatus,
  triggerSync as tauriTriggerSync,
  updateSyncSettings as tauriUpdateSyncSettings,
  type SyncSettings,
  type SyncStatusPayload,
} from '$lib/utils/tauri';

export type SyncStatusKind = 'idle' | 'syncing' | 'error';

export interface AccountSyncState {
  status:        SyncStatusKind;
  folder:        string | null;
  lastSyncedAt:  string | null;
  error:         string | null;
}

interface SyncStatusEvent {
  account_id: string;
  status:     string;
  folder:     string | null;
  error:      string | null;
}

interface NewMessagesEvent {
  account_id:  string;
  folder_name: string;
  count:       number;
}

type NewMessagesCb = (event: NewMessagesEvent) => void;

class SyncStore {
  statuses  = $state<Record<string, AccountSyncState>>({});
  settings  = $state<Record<string, SyncSettings>>({});

  private newMessagesCbs: NewMessagesCb[] = [];
  private initialized = false;

  async init(accountIds: string[]) {
    if (this.initialized) return;
    this.initialized = true;

    // Load initial statuses and settings for all accounts
    await Promise.all(accountIds.map(async (id) => {
      const [status, settings] = await Promise.all([
        getSyncStatus(id).catch(() => null),
        getSyncSettings(id).catch(() => null),
      ]);
      if (status) {
        this.statuses[id] = {
          status:       (status.status ?? 'idle') as SyncStatusKind,
          folder:       status.folder ?? null,
          lastSyncedAt: status.last_synced_at ?? null,
          error:        status.error ?? null,
        };
      }
      if (settings) {
        this.settings[id] = settings;
      }
    }));

    // Subscribe to sync status events
    await listen<SyncStatusEvent>('sync://status', ({ payload }) => {
      const prev = this.statuses[payload.account_id];
      this.statuses[payload.account_id] = {
        status:       (payload.status ?? 'idle') as SyncStatusKind,
        folder:       payload.folder ?? null,
        lastSyncedAt: prev?.lastSyncedAt ?? null,
        error:        payload.error ?? null,
      };
    });

    // Subscribe to new-messages events
    await listen<NewMessagesEvent>('sync://new-messages', ({ payload }) => {
      this.newMessagesCbs.forEach(cb => cb(payload));
    });
  }

  isSyncing(accountId: string): boolean {
    return this.statuses[accountId]?.status === 'syncing';
  }

  hasError(accountId: string): boolean {
    return this.statuses[accountId]?.status === 'error';
  }

  getError(accountId: string): string | null {
    return this.statuses[accountId]?.error ?? null;
  }

  async triggerSync(accountId: string) {
    await tauriTriggerSync(accountId);
  }

  async updateSettings(accountId: string, lookback: string, mode: string) {
    await tauriUpdateSyncSettings(accountId, lookback, mode);
    this.settings[accountId] = {
      ...(this.settings[accountId] ?? {}),
      account_id:    accountId,
      sync_lookback: lookback,
      sync_mode:     mode,
    };
  }

  onNewMessages(cb: NewMessagesCb): () => void {
    this.newMessagesCbs.push(cb);
    return () => {
      this.newMessagesCbs = this.newMessagesCbs.filter(f => f !== cb);
    };
  }

  /** Call when a new account is added so it gets tracked immediately. */
  async addAccount(accountId: string) {
    const [status, settings] = await Promise.all([
      getSyncStatus(accountId).catch(() => null),
      getSyncSettings(accountId).catch(() => null),
    ]);
    if (status) {
      this.statuses[accountId] = {
        status:       (status.status ?? 'idle') as SyncStatusKind,
        folder:       status.folder ?? null,
        lastSyncedAt: status.last_synced_at ?? null,
        error:        status.error ?? null,
      };
    }
    if (settings) this.settings[accountId] = settings;
  }

  removeAccount(accountId: string) {
    delete this.statuses[accountId];
    delete this.settings[accountId];
  }
}

export const syncStore = new SyncStore();

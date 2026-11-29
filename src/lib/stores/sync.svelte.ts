import { api, type CoreEvent, type SyncSettings, type SyncStatus } from '$lib/api';

type FolderChanged  = Extract<CoreEvent, { type: 'folder_changed' }>;
type FoldersChanged = Extract<CoreEvent, { type: 'folders_changed' }>;
export type MarkReadProgress = Extract<CoreEvent, { type: 'mark_read_progress' }>;

class SyncStore {
  statuses = $state<Record<string, SyncStatus>>({});
  settings = $state<Record<string, SyncSettings>>({});
  /** Ticks every 30 s so "last synced N min ago" labels stay current. */
  private now = $state(Date.now());

  private folderChangedCbs:  ((e: FolderChanged) => void)[]  = [];
  private foldersChangedCbs: ((e: FoldersChanged) => void)[] = [];
  private markReadCbs:       ((e: MarkReadProgress) => void)[] = [];
  private initialized = false;

  async init(accountIds: string[]) {
    if (this.initialized) return;
    this.initialized = true;

    await api.onEvent(event => {
      switch (event.type) {
        case 'sync_status':
          this.statuses[event.status.account_id] = event.status;
          break;
        case 'folder_changed':
          this.folderChangedCbs.forEach(cb => cb(event));
          break;
        case 'folders_changed':
          this.foldersChangedCbs.forEach(cb => cb(event));
          break;
        case 'mark_read_progress':
          this.markReadCbs.forEach(cb => cb(event));
          break;
      }
    });
    await Promise.all(accountIds.map(id => this.addAccount(id)));
    setInterval(() => { this.now = Date.now(); }, 30_000);
  }

  /** Start tracking an account (initial status + settings). */
  async addAccount(accountId: string) {
    const [status, settings] = await Promise.all([
      api.getSyncStatus(accountId).catch(() => null),
      api.getSyncSettings(accountId).catch(() => null),
    ]);
    if (status && !this.statuses[accountId]) this.statuses[accountId] = status;
    if (settings) this.settings[accountId] = settings;
  }

  removeAccount(accountId: string) {
    delete this.statuses[accountId];
    delete this.settings[accountId];
  }

  isSyncing(accountId: string): boolean {
    return this.statuses[accountId]?.state === 'syncing';
  }

  hasError(accountId: string): boolean {
    return this.statuses[accountId]?.state === 'error';
  }

  getError(accountId: string): string | null {
    return this.statuses[accountId]?.error ?? null;
  }

  /**
   * Download progress for a folder that is fetching more than a handful of
   * messages (initial sync, back-fill), or null.
   */
  progressFor(accountId: string, folderId?: string): { done: number; total: number | null; folderId: string } | null {
    const s = this.statuses[accountId];
    if (!s || s.state !== 'syncing' || !s.progress || !s.folder_id) return null;
    if (folderId !== undefined && s.folder_id !== folderId) return null;
    const { done, total } = s.progress;
    if (total !== null && (total <= 20 || done >= total)) return null;
    return { done, total, folderId: s.folder_id };
  }

  /** Human-readable "Last synced …" text, or null if never synced. */
  lastSyncedLabel(accountId: string): string | null {
    const iso = this.statuses[accountId]?.last_synced_at;
    if (!iso) return null;
    const then = new Date(iso);
    if (Number.isNaN(then.getTime())) return null;
    const mins = Math.floor((this.now - then.getTime()) / 60_000);
    if (mins < 1)  return 'Last synced just now';
    if (mins < 60) return `Last synced ${mins} min ago`;
    const hours = Math.floor(mins / 60);
    if (hours < 24) return `Last synced ${hours} h ago`;
    return `Last synced ${then.toLocaleDateString([], { month: 'short', day: 'numeric' })}`;
  }

  async triggerSync(accountId: string) {
    await api.syncNow(accountId, null);
  }

  async updateSettings(accountId: string, lookback: SyncSettings['sync_lookback'], mode: SyncSettings['sync_mode']) {
    const settings: SyncSettings = { account_id: accountId, sync_lookback: lookback, sync_mode: mode };
    await api.updateSyncSettings(settings);
    this.settings[accountId] = settings;
  }

  onFolderChanged(cb: (e: FolderChanged) => void): () => void {
    this.folderChangedCbs.push(cb);
    return () => { this.folderChangedCbs = this.folderChangedCbs.filter(f => f !== cb); };
  }

  onFoldersChanged(cb: (e: FoldersChanged) => void): () => void {
    this.foldersChangedCbs.push(cb);
    return () => { this.foldersChangedCbs = this.foldersChangedCbs.filter(f => f !== cb); };
  }

  onMarkReadProgress(cb: (e: MarkReadProgress) => void): () => void {
    this.markReadCbs.push(cb);
    return () => { this.markReadCbs = this.markReadCbs.filter(f => f !== cb); };
  }
}

export const syncStore = new SyncStore();

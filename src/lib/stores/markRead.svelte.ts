// Mark all as read on the server runs in the background (on Outlook it sets
// each message on its own, at the pace Microsoft allows): its progress per
// folder, shown in the message list with a Stop button.

import { api, errorMessage } from '$lib/api';
import { syncStore, type MarkReadProgress } from '$lib/stores/sync.svelte';
import { folderStore } from '$lib/stores/folders.svelte';
import { messageStore } from '$lib/stores/messages.svelte';

/** Jobs that finish sooner than this never show (IMAP: one command). */
const SHOW_AFTER_MS = 800;

export interface MarkReadJob {
  accountId: string;
  folderId:  string;
  done:      number;
  /** 0 while still counting. */
  total:     number;
  shown:     boolean;
  stopping:  boolean;
}

class MarkReadStore {
  jobs = $state<MarkReadJob[]>([]);

  /** Jobs running long enough to show. */
  shown = $derived(this.jobs.filter(j => j.shown));

  constructor() {
    syncStore.onMarkReadProgress(e => this.update(e));
  }

  private find(accountId: string, folderId: string): MarkReadJob | undefined {
    return this.jobs.find(j => j.accountId === accountId && j.folderId === folderId);
  }

  private update(e: MarkReadProgress) {
    const job = this.find(e.account_id, e.folder_id);
    if (!e.finished) {
      if (job) {
        job.done = e.done;
        job.total = e.total;
        return;
      }
      this.jobs.push({
        accountId: e.account_id, folderId: e.folder_id, done: e.done, total: e.total, shown: false, stopping: false,
      });
      setTimeout(() => {
        const started = this.find(e.account_id, e.folder_id);
        if (started) started.shown = true;
      }, SHOW_AFTER_MS);
      return;
    }
    this.jobs = this.jobs.filter(j => j !== job);
    // Unread counts as the server has them now.
    folderStore.refreshCountsSoon(e.account_id);
    api.syncNow(e.account_id, e.folder_id).catch(err => console.error('sync request failed:', err));
    if (e.error) {
      messageStore.actionError = `Couldn't mark all of ${this.folderName(e.account_id, e.folder_id)} as read: ${e.error}`;
    }
  }

  folderName(accountId: string, folderId: string): string {
    const f = folderStore.getFolders(accountId).find(f => f.id === folderId);
    return `“${f ? (f.name.split(f.delimiter ?? '/').pop() ?? f.name) : folderId}”`;
  }

  async stop(job: MarkReadJob) {
    job.stopping = true;
    try {
      await api.stopMarkFolderRead(job.accountId, job.folderId);
    } catch (e) {
      job.stopping = false;
      messageStore.actionError = `Couldn't stop: ${errorMessage(e)}`;
    }
  }
}

export const markReadStore = new MarkReadStore();

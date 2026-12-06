// Opening a folder or All Inboxes from the sidebar.

import { accountStore } from '$lib/stores/accounts.svelte';
import { folderStore, UNIFIED_FOLDER } from '$lib/stores/folders.svelte';
import { messageStore } from '$lib/stores/messages.svelte';
import { backToList } from '$lib/readingView';

/** Show one account's folder; resolves once its messages are listed. */
export function openFolder(accountId: string, folderId: string): Promise<void> {
  backToList();
  if (accountStore.activeAccountId !== accountId) accountStore.activeAccountId = accountId;
  folderStore.setActive(folderId);
  messageStore.clear();
  return messageStore.load(accountId, folderId);
}

/** Show All Inboxes (the Inboxes of the accounts chosen in settings). */
export function openUnified() {
  backToList();
  folderStore.setActive(UNIFIED_FOLDER);
  messageStore.clear();
  messageStore.loadUnified(folderStore.unifiedSources);
}

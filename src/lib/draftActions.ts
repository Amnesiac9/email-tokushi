// Opening a draft from outside the compose pane (draft tabs, the outbox).

import { draftStore, type Draft } from '$lib/stores/draft.svelte';
import { messageStore } from '$lib/stores/messages.svelte';
import { accountStore } from '$lib/stores/accounts.svelte';
import { folderStore } from '$lib/stores/folders.svelte';
import { outboxStore, type Outgoing } from '$lib/stores/outbox.svelte';

/** Open a draft in the compose pane, showing the email it replies to. */
export function openDraft(draft: Pick<Draft, 'id' | 'accountId' | 'replyToId' | 'folderId'>) {
  if (draft.id === draftStore.activeDraftId) return;
  draftStore.restoreDraft(draft.id);

  // The original, in its own account: switch folder unless it's in view
  // (All Inboxes included), then select it.
  const aid = draft.accountId;
  if (draft.replyToId !== null && draft.folderId) {
    if (!messageStore.inView(aid, draft.folderId)) {
      accountStore.activeAccountId = aid;
      folderStore.setActive(draft.folderId);
      messageStore.load(aid, draft.folderId);
    }
    messageStore.select(draft.replyToId);
  }
}

/** Stop a message before it goes and open its draft again, as it was. */
export async function cancelSend(o: Outgoing) {
  if (!(await outboxStore.cancel(o))) return;
  const draft = draftStore.drafts.find(d => d.id === o.item.draft_id);
  if (draft) openDraft(draft);
}

<script lang="ts">
  import MessageListItem from './MessageListItem.svelte';
  import MessageListSkeleton from './MessageListSkeleton.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { draftStore } from '$lib/stores/draft.svelte';

  function selectMessage(uid: number) {
    const aid = accountStore.activeAccountId;
    if (!aid) return;

    // ── Drafts folder: open composer instead of raw email viewer ──────────────
    // When the user clicks a message inside the Drafts folder, check whether we
    // have a matching local draft.  If so, navigate to the original email and
    // open the compose pane — the viewer shows the email being replied to.
    if (folderStore.isDraftsFolder) {
      const msg = messageStore.messages.find(m => m.uid === uid);
      if (msg) {
        const matchingDraft = draftStore.drafts.find(
          d => d.accountId === aid && d.subject === msg.subject
        );
        if (matchingDraft) {
          if (matchingDraft.replyToUid !== null && matchingDraft.folderName) {
            // Switch to the original email's folder and select it.
            // messageStore.select sets selectedUid synchronously, then fetches
            // the body async — compose opens immediately.
            folderStore.setActive(matchingDraft.folderName);
            messageStore.load(aid, matchingDraft.folderName);
            messageStore.select(aid, matchingDraft.replyToUid, matchingDraft.folderName);
          }
          // Open the draft in the compose pane.
          draftStore.restoreDraft(matchingDraft.id);
          return;
        }
      }
    }

    messageStore.select(aid, uid, folderStore.activeFolder);
  }
</script>

<div class="message-list-header">
  <span>{folderStore.activeFolder}</span>
  {#if messageStore.messages.length > 0}
    <span style="font-size:var(--text-xs);color:var(--text-tertiary);font-weight:400">
      {messageStore.messages.length}
    </span>
  {/if}
</div>

<div style="overflow-y:auto;flex:1">
  {#if messageStore.loading && messageStore.messages.length === 0}
    <MessageListSkeleton />
  {:else if messageStore.messages.length === 0}
    <div class="empty-state">
      <svg width="32" height="32" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" style="opacity:0.3">
        <rect x="2" y="4" width="20" height="16" rx="2"/>
        <path d="m22 7-8.97 5.7a1.94 1.94 0 0 1-2.06 0L2 7"/>
      </svg>
      <span>No messages</span>
    </div>
  {:else}
    {#each messageStore.messages as message (message.uid)}
      <MessageListItem
        {message}
        selected={messageStore.selectedUid === message.uid}
        hasDraft={draftStore.drafts.some(
          d => d.replyToUid === message.uid &&
               d.accountId === accountStore.activeAccountId
        )}
        onclick={() => selectMessage(message.uid)}
      />
    {/each}
  {/if}
</div>

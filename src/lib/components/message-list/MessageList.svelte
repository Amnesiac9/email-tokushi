<script lang="ts">
  import MessageListItem from './MessageListItem.svelte';
  import MessageListSkeleton from './MessageListSkeleton.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { draftStore } from '$lib/stores/draft.svelte';
  import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';

  function selectMessage(uid: number) {
    const aid = accountStore.activeAccountId;
    if (!aid) return;

    // ── Drafts folder: open composer instead of raw email viewer ──────────────
    if (folderStore.isDraftsFolder) {
      const msg = messageStore.messages.find(m => m.uid === uid);
      if (msg) {
        const matchingDraft = draftStore.drafts.find(
          d => d.accountId === aid && d.subject === msg.subject
        );
        if (matchingDraft) {
          if (matchingDraft.replyToUid !== null && matchingDraft.folderName) {
            folderStore.setActive(matchingDraft.folderName);
            messageStore.load(aid, matchingDraft.folderName);
            messageStore.select(aid, matchingDraft.replyToUid, matchingDraft.folderName);
          }
          draftStore.restoreDraft(matchingDraft.id);
          return;
        }
      }
    }

    messageStore.select(aid, uid, folderStore.activeFolder);
  }

  // ── Pinned-first sort ─────────────────────────────────────────────────────
  const aid    = $derived(accountStore.activeAccountId ?? '');
  const folder = $derived(folderStore.activeFolder ?? '');

  const pinnedMessages   = $derived(
    messageStore.messages.filter(m => messageFlagsStore.isPinned(aid, folder, m.uid))
  );
  const unpinnedMessages = $derived(
    messageStore.messages.filter(m => !messageFlagsStore.isPinned(aid, folder, m.uid))
  );

  let scrollEl = $state<HTMLDivElement | null>(null);

  function onScroll() {
    if (!scrollEl || !aid || !folder) return;
    const { scrollTop, scrollHeight, clientHeight } = scrollEl;
    if (scrollHeight - scrollTop - clientHeight < 200) {
      messageStore.loadMore(aid, folder);
    }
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

<div style="overflow-y:auto;flex:1" bind:this={scrollEl} onscroll={onScroll}>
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
    <!-- Pinned section -->
    {#if pinnedMessages.length > 0}
      <div class="pin-section-divider">
        <svg width="9" height="9" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
          <line x1="12" y1="17" x2="12" y2="22"/>
          <path d="M5 17h14v-1.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V6h1a2 2 0 0 0 0-4H8a2 2 0 0 0 0 4h1v4.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24Z"/>
        </svg>
        Pinned
      </div>
      {#each pinnedMessages as message (message.uid)}
        <MessageListItem
          {message}
          accountId={aid}
          folderName={folder}
          selected={messageStore.selectedUid === message.uid}
          hasDraft={draftStore.drafts.some(
            d => d.replyToUid === message.uid && d.accountId === aid
          )}
          onclick={() => selectMessage(message.uid)}
        />
      {/each}
    {/if}

    <!-- Regular (unpinned) section -->
    {#if pinnedMessages.length > 0 && unpinnedMessages.length > 0}
      <div class="pin-section-divider pin-section-divider--rest">All</div>
    {/if}
    {#each unpinnedMessages as message (message.uid)}
      <MessageListItem
        {message}
        accountId={aid}
        folderName={folder}
        selected={messageStore.selectedUid === message.uid}
        hasDraft={draftStore.drafts.some(
          d => d.replyToUid === message.uid && d.accountId === aid
        )}
        onclick={() => selectMessage(message.uid)}
      />
    {/each}
  {/if}

  {#if messageStore.loadingMore}
    <div class="load-more-spinner">
      <svg class="spin" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round">
        <path d="M21 12a9 9 0 1 1-9-9"/>
      </svg>
    </div>
  {/if}
</div>

<style>
  .load-more-spinner {
    display: flex;
    justify-content: center;
    padding: 12px;
    color: var(--text-tertiary);
  }

  .spin {
    animation: spin 0.8s linear infinite;
  }

  @keyframes spin {
    from { transform: rotate(0deg); }
    to   { transform: rotate(360deg); }
  }
</style>

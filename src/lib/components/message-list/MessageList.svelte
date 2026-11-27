<script lang="ts">
  import MessageListItem from './MessageListItem.svelte';
  import MessageListSkeleton from './MessageListSkeleton.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { draftStore } from '$lib/stores/draft.svelte';
  import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';
  import { syncStore } from '$lib/stores/sync.svelte';

  function selectMessage(id: number) {
    const aid = accountStore.activeAccountId;
    if (!aid) return;

    // ── Drafts folder: open composer instead of raw email viewer ──────────────
    if (folderStore.isDraftsFolder) {
      const msg = messageStore.messages.find(m => m.id === id);
      if (msg) {
        const matchingDraft = draftStore.drafts.find(
          d => d.accountId === aid && d.subject === msg.subject
        );
        if (matchingDraft) {
          if (matchingDraft.replyToId !== null && matchingDraft.folderId) {
            folderStore.setActive(matchingDraft.folderId);
            messageStore.load(aid, matchingDraft.folderId);
            messageStore.select(matchingDraft.replyToId);
          }
          draftStore.restoreDraft(matchingDraft.id);
          return;
        }
      }
    }

    messageStore.select(id);
  }

  // ── Pinned-first sort ─────────────────────────────────────────────────────
  const aid    = $derived(accountStore.activeAccountId ?? '');
  const folder = $derived(folderStore.activeFolder ?? '');

  const pinnedMessages   = $derived(messageStore.messages.filter(m => messageFlagsStore.isPinned(m.id)));
  const unpinnedMessages = $derived(messageStore.messages.filter(m => !messageFlagsStore.isPinned(m.id)));

  /** Download progress while this folder's mail is still arriving. */
  const progress = $derived(aid ? syncStore.progressFor(aid, folder) : null);

  let scrollEl = $state<HTMLDivElement | null>(null);

  function onScroll() {
    if (!scrollEl) return;
    const { scrollTop, scrollHeight, clientHeight } = scrollEl;
    if (scrollHeight - scrollTop - clientHeight < 200) {
      messageStore.loadMore();
    }
  }

  // Delete key removes the open message (not while typing).
  function onKeydown(e: KeyboardEvent) {
    if (e.key !== 'Delete' || messageStore.selectedId === null) return;
    const t = e.target as HTMLElement | null;
    if (t && (t.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName))) return;
    e.preventDefault();
    messageStore.remove(messageStore.selectedId);
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div class="message-list-header">
  <span>{folderStore.activeFolderName}</span>
  {#if progress}
    <span class="sync-progress" title="Downloading mail">
      <svg class="spin" width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round">
        <path d="M21 12a9 9 0 1 1-9-9"/>
      </svg>
      {progress.done.toLocaleString()}{progress.total !== null ? ` / ${progress.total.toLocaleString()}` : ''}
    </span>
  {:else if messageStore.messages.length > 0}
    <span style="font-size:var(--text-xs);color:var(--text-tertiary);font-weight:400">
      {messageStore.messages.length}{messageStore.hasMore ? '+' : ''}
    </span>
  {/if}
</div>

{#if messageStore.actionError}
  <div class="action-error" role="alert">
    <span>{messageStore.actionError}</span>
    <button type="button" aria-label="Dismiss" onclick={() => (messageStore.actionError = null)}>×</button>
  </div>
{/if}

<div style="overflow-y:auto;flex:1" bind:this={scrollEl} onscroll={onScroll}>
  {#if messageStore.loading && messageStore.messages.length === 0}
    <MessageListSkeleton />
  {:else if messageStore.messages.length === 0 && progress}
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
      {#each pinnedMessages as message (message.id)}
        <MessageListItem
          {message}
          accountId={aid}
          selected={messageStore.selectedId === message.id}
          hasDraft={draftStore.drafts.some(d => d.replyToId === message.id)}
          onclick={() => selectMessage(message.id)}
        />
      {/each}
    {/if}

    <!-- Regular (unpinned) section -->
    {#if pinnedMessages.length > 0 && unpinnedMessages.length > 0}
      <div class="pin-section-divider pin-section-divider--rest">All</div>
    {/if}
    {#each unpinnedMessages as message (message.id)}
      <MessageListItem
        {message}
        accountId={aid}
        selected={messageStore.selectedId === message.id}
        hasDraft={draftStore.drafts.some(d => d.replyToId === message.id)}
        onclick={() => selectMessage(message.id)}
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
  .sync-progress {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: var(--text-xs);
    font-weight: 400;
    color: var(--text-tertiary);
    font-variant-numeric: tabular-nums;
  }

  .action-error {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 6px 8px 0;
    padding: 6px 10px;
    border-radius: 6px;
    font-size: var(--text-xs);
    color: var(--text-primary);
    background: color-mix(in srgb, var(--color-error, #d4614e) 18%, transparent);
  }

  .action-error span { flex: 1; }

  .action-error button {
    background: none;
    border: none;
    color: var(--text-secondary);
    cursor: pointer;
    font-size: 14px;
    line-height: 1;
  }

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

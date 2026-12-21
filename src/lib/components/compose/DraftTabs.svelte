<script lang="ts">
  import { clock } from '$lib/stores/clock.svelte';
  import Modal from '$lib/components/ui/Modal.svelte';
  import SendLater from './SendLater.svelte';
  import Icon from '$lib/components/ui/Icon.svelte';
  import { draftStore } from '$lib/stores/draft.svelte';
  import { outboxStore, outgoingKey, whenLabel } from '$lib/stores/outbox.svelte';
  import { cancelSend, openDraft } from '$lib/draftActions';

  function truncate(s: string, max = 28): string {
    return s.length <= max ? s : s.slice(0, max - 1) + '…';
  }

  /** The scheduled message whose panel is open, and its tab. */
  let managing = $state<{ key: string; el: HTMLElement } | null>(null);
  const managed = $derived(managing ? outboxStore.scheduled.find(o => outgoingKey(o) === managing!.key) ?? null : null);

  function manage(key: string, el: HTMLElement) {
    managing = managing?.key === key ? null : { key, el };
  }

  // Tabs shrink to fit; past their smallest the list scrolls sideways (the
  // wheel scrolls it too). WebKitGTK keeps a stale scroll offset when the
  // tabs fit again, so it's put back whenever the list or its tabs resize.
  let list = $state<HTMLDivElement | null>(null);

  function clampScroll() {
    if (!list) return;
    const max = Math.max(0, list.scrollWidth - list.clientWidth);
    if (list.scrollLeft > max) list.scrollLeft = max;
  }

  $effect(() => {
    const el = list;
    if (!el) return;
    const ro = new ResizeObserver(clampScroll);
    ro.observe(el);
    for (const child of el.children) ro.observe(child);
    const mo = new MutationObserver(() => {
      ro.disconnect();
      ro.observe(el);
      for (const child of el.children) ro.observe(child);
      clampScroll();
    });
    mo.observe(el, { childList: true });
    return () => { ro.disconnect(); mo.disconnect(); };
  });

  function onWheel(e: WheelEvent) {
    if (!list || list.scrollWidth <= list.clientWidth) return;
    const delta = Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
    if (delta === 0) return;
    e.preventDefault();
    list.scrollLeft += delta;
  }
</script>

<!-- Thin tab bar — visible when there are any drafts (backgrounded or active) -->
<div class="draft-tabs-bar">
  <span class="draft-tabs-label">Drafts</span>

  <div class="draft-tabs-list" bind:this={list} onwheel={onWheel}>
    {#each draftStore.trayDrafts as draft (draft.id)}
      {@const isActive = draft.id === draftStore.activeDraftId}
      <div
        class="draft-tab"
        class:active={isActive}
        role="button"
        tabindex="0"
        onclick={() => openDraft(draft)}
        onkeydown={(e) => e.key === 'Enter' && openDraft(draft)}
        title={draft.subject || '(no subject)'}
      >
        {#if draft.replyToId === null}
          <!-- Compose icon for new emails -->
          <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" style="flex-shrink:0;opacity:0.6">
            <path d="M11 4H4a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"/>
            <path d="M18.5 2.5a2.121 2.121 0 0 1 3 3L12 15l-4 1 1-4 9.5-9.5z"/>
          </svg>
        {:else}
          <!-- Reply icon -->
          <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" style="flex-shrink:0;opacity:0.6">
            <polyline points="9 17 4 12 9 7"/>
            <path d="M20 18v-2a4 4 0 0 0-4-4H4"/>
          </svg>
        {/if}
        <span class="draft-tab-subject">{truncate(draft.subject || '(no subject)')}</span>
        {#if draft.isDirty}
          <span class="draft-tab-dot" title="Unsaved changes"></span>
        {/if}
        <!-- Close button on tab -->
        <button
          class="draft-tab-close"
          onclick={(e) => {
            e.stopPropagation();
            draftStore.requestClose(draft.id);
          }}
          title="Close draft"
          aria-label="Close draft"
        >
          <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3">
            <line x1="18" y1="6" x2="6" y2="18"/>
            <line x1="6"  y1="6" x2="18" y2="18"/>
          </svg>
        </button>
      </div>
    {/each}
    {#each outboxStore.scheduled as o (outgoingKey(o))}
      {@const key = outgoingKey(o)}
      <div
        class="draft-tab scheduled"
        class:active={managing?.key === key}
        role="button"
        tabindex="0"
        onclick={(e) => manage(key, e.currentTarget)}
        onkeydown={(e) => e.key === 'Enter' && manage(key, e.currentTarget)}
        title={o.item.on_server
          ? `${o.item.subject || '(no subject)'}: Outlook sends it ${whenLabel(o.item.send_at, clock.today)}, even if Tokushi is closed`
          : `${o.item.subject || '(no subject)'}: Tokushi sends it ${whenLabel(o.item.send_at, clock.today)} if it's running then`}
      >
        <Icon name="clock" size={11} />
        <span class="draft-tab-when">{whenLabel(o.item.send_at, clock.today)}</span>
        <span class="draft-tab-subject">{truncate(o.item.subject || '(no subject)', 22)}</span>
      </div>
    {/each}
  </div>
</div>

{#if managed && managing}
  <SendLater
    anchorEl={managing.el}
    accountId={managed.item.account_id}
    scheduled={managed}
    onpick={(at) => outboxStore.reschedule(managed, at)}
    onsendnow={() => outboxStore.reschedule(managed, new Date())}
    onedit={() => cancelSend(managed)}
    onclose={() => (managing = null)}
  />
{/if}

<!-- ── Save / Discard dialog ──────────────────────────────────────────────────── -->
{#if draftStore.showCloseDialog}
  {@const pending = draftStore.drafts.find(d => d.id === draftStore.pendingCloseId)}
  {@const hasContent = !!(pending?.bodyText.trim() || pending?.toAddress.trim() || pending?.subject.trim())}
  <Modal
    open={true}
    title={hasContent ? 'Save draft?' : 'Discard draft?'}
    onclose={() => draftStore.cancelClose()}
  >
    {#snippet body()}
      <p style="margin:0;color:var(--text-secondary)">
        {#if hasContent}
          "<strong>{truncate(pending?.subject || 'No subject', 40)}</strong>" has unsaved changes.
        {:else}
          This draft is empty. Discard it or keep it in the draft tray?
        {/if}
      </p>
    {/snippet}
    {#snippet footer()}
      <button
        class="modal-btn modal-btn-secondary"
        onclick={() => draftStore.discardPending()}
      >Discard</button>
      {#if hasContent}
        <button
          class="modal-btn modal-btn-primary"
          onclick={() => draftStore.savePending()}
        >Save Draft</button>
      {:else}
        <button
          class="modal-btn modal-btn-primary"
          onclick={() => draftStore.keepPending()}
        >Keep</button>
      {/if}
    {/snippet}
  </Modal>
{/if}

<style>
  .draft-tabs-bar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 10px;
    height: 32px;
    border-top: 1px solid var(--border-subtle);
    background: var(--bg-inset);
    flex-shrink: 0;
    overflow: hidden;
  }

  .draft-tabs-label {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    font-weight: var(--weight-semibold);
    letter-spacing: var(--tracking-wider);
    text-transform: uppercase;
    flex-shrink: 0;
    padding-right: 4px;
    border-right: 1px solid var(--border-subtle);
  }

  .draft-tabs-list {
    display: flex;
    align-items: center;
    gap: 3px;
    overflow-x: auto;
    flex: 1;
    min-width: 0;
    /* No scrollbar (the bar is too thin for one): the wheel scrolls it. */
    scrollbar-width: none;
  }
  .draft-tabs-list::-webkit-scrollbar { display: none; }

  .draft-tab {
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 3px 8px;
    border: 1px solid var(--border-subtle);
    border-radius: 4px;
    background: var(--bg-elevated);
    color: var(--text-secondary);
    font-size: var(--text-xs);
    cursor: pointer;
    transition: background 80ms, color 80ms, border-color 80ms;
    white-space: nowrap;
    /* Shrink to share the bar, down to a readable stub. */
    flex: 0 1 auto;
    min-width: 72px;
    user-select: none;
  }

  .draft-tab:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
    border-color: var(--border-muted);
  }

  .draft-tab.active {
    background: var(--accent-dim);
    color: var(--accent);
    border-color: var(--accent-border);
  }

  .draft-tab-subject {
    min-width: 0;
    max-width: 160px;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .draft-tab.scheduled {
    border-style: dashed;
  }

  .draft-tab-when {
    color: var(--accent);
    font-weight: var(--weight-semibold);
  }

  /* Unsaved-changes dot */
  .draft-tab-dot {
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: var(--accent);
    flex-shrink: 0;
  }

  .draft-tab-close {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 14px;
    height: 14px;
    border: none;
    border-radius: 3px;
    background: transparent;
    color: var(--text-tertiary);
    cursor: pointer;
    padding: 0;
    flex-shrink: 0;
    transition: background 80ms, color 80ms;
    margin-left: 1px;
  }

  .draft-tab-close:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .draft-tab.active .draft-tab-close:hover {
    background: rgba(200, 168, 130, 0.25);
    color: var(--accent);
  }
</style>

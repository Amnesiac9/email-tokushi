<script lang="ts">
  import { clock } from '$lib/stores/clock.svelte';
  // Sending, at the bottom of the window: the countdown before a delayed
  // send (with Cancel, which reopens the draft), sending, sent, and failures.
  import Icon from '../ui/Icon.svelte';
  import { isScheduled, outboxStore, outgoingKey, sendProblem, whenLabel, type Outgoing } from '$lib/stores/outbox.svelte';
  import { draftStore } from '$lib/stores/draft.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { cancelSend, openDraft } from '$lib/draftActions';

  const R = 9;
  const RING = 2 * Math.PI * R;

  function draftOf(o: Outgoing) {
    return draftStore.drafts.find(d => d.id === o.item.draft_id);
  }

  /** Outlook holds scheduled mail on its server; elsewhere Tokushi has to be running. */
  function heldByOutlook(o: Outgoing): boolean {
    return o.item.on_server || accountStore.accounts.find(a => a.id === o.item.account_id)?.provider === 'outlook';
  }

  function openFailed(o: Outgoing) {
    const draft = draftOf(o);
    if (draft) openDraft(draft);
    outboxStore.dismiss(o);
  }
</script>

{#if outboxStore.toasts.length || outboxStore.problem}
  <div class="outbox" role="region" aria-label="Sending">
    {#if outboxStore.problem}
      <div class="ob failed" role="alert">
        <span class="ob-icon"><Icon name="alert" size={16} /></span>
        <div class="ob-text"><span class="ob-wrap">{outboxStore.problem}</span></div>
        <button class="ob-x" aria-label="Close" title="Close" onclick={() => (outboxStore.problem = null)}>
          <Icon name="close" size={12} strokeWidth={2.5} />
        </button>
      </div>
    {/if}
    {#each outboxStore.toasts as o (outgoingKey(o))}
      {@const status = o.item.status}
      {@const scheduled = isScheduled(o)}
      {@const left = status === 'queued' && !scheduled ? outboxStore.secondsLeft(o) : 0}
      {#if scheduled}
        <div class="ob" role="status">
          <span class="ob-icon"><Icon name="clock" size={16} /></span>
          <div class="ob-text">
            <span class="ob-state">Scheduled for {whenLabel(o.item.send_at, clock.today)}</span>
            <span class="ob-subject">{o.item.subject.trim() || '(no subject)'}</span>
            <span class="ob-note" class:warn={!heldByOutlook(o)}>
              {heldByOutlook(o)
                ? 'Outlook sends it then, even if Tokushi is closed.'
                : 'Tokushi sends it then, so it has to be running (the tray is fine).'}
            </span>
          </div>
          <button class="ob-btn" disabled={o.cancelling} onclick={() => cancelSend(o)}>Undo</button>
        </div>
      {:else}
      <div class="ob" class:failed={status === 'failed'} role={status === 'failed' ? 'alert' : 'status'}>
        <span class="ob-icon" class:sent={status === 'sent'}>
          {#if left > 0}
            <svg class="ob-ring" viewBox="0 0 24 24" width="24" height="24" aria-hidden="true">
              <circle class="ob-track" cx="12" cy="12" r={R} />
              <circle
                class="ob-arc"
                cx="12"
                cy="12"
                r={R}
                stroke-dasharray={RING}
                stroke-dashoffset={RING * (1 - outboxStore.waitLeft(o))}
              />
            </svg>
            <span class="ob-count">{left}</span>
          {:else if status === 'queued' || status === 'sending'}
            <svg class="ob-spin" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true">
              <path d="M21 12a9 9 0 1 1-9-9" />
            </svg>
          {:else if status === 'sent'}
            <Icon name="check" size={16} strokeWidth={2.5} />
          {:else}
            <Icon name="alert" size={16} />
          {/if}
        </span>

        <div class="ob-text">
          <span class="ob-state">
            {#if left > 0}
              Sending in {left} s
            {:else if status === 'queued' || status === 'sending'}
              Sending…
            {:else if status === 'sent'}
              Sent
            {:else}
              Couldn't send
            {/if}
          </span>
          <span class="ob-subject" title={o.item.to_address}>{o.item.subject.trim() || '(no subject)'}</span>
          {#if status === 'failed'}
            <span class="ob-error" title={o.item.error?.message ?? ''}>{sendProblem(o.item.error)}</span>
          {/if}
        </div>

        {#if left > 0}
          <button class="ob-btn" disabled={o.cancelling} onclick={() => cancelSend(o)}>Cancel</button>
        {:else if status === 'failed'}
          {#if draftOf(o)}
            <button class="ob-btn" onclick={() => openFailed(o)}>Open draft</button>
          {/if}
          <button class="ob-x" aria-label="Close" title="Close" onclick={() => outboxStore.dismiss(o)}>
            <Icon name="close" size={12} strokeWidth={2.5} />
          </button>
        {/if}
      </div>
      {/if}
    {/each}
  </div>
{/if}

<style>
  .outbox {
    position: fixed;
    left: 50%;
    /* Clear of the draft tabs along the bottom of the reading pane. */
    bottom: 44px;
    z-index: 450;
    width: min(380px, calc(100vw - 32px));
    transform: translateX(-50%);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .ob {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 10px 8px 10px;
    border: 1px solid var(--border-muted);
    border-radius: 10px;
    background: var(--bg-elevated);
    box-shadow: var(--shadow-md);
    font-size: calc(12.5px * var(--text-scale));
    color: var(--text-primary);
    animation: ob-in 140ms ease-out;
  }

  .ob.failed {
    border-color: color-mix(in srgb, var(--color-error) 50%, transparent);
  }

  @keyframes ob-in {
    from { opacity: 0; transform: translateY(6px); }
  }

  .ob-icon {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    width: 24px;
    height: 24px;
    color: var(--accent);
  }

  .ob-icon.sent { color: var(--color-success); }
  .ob.failed .ob-icon { color: var(--color-error); }

  .ob-ring {
    position: absolute;
    inset: 0;
    transform: rotate(-90deg);
  }

  .ob-track {
    fill: none;
    stroke: var(--border-muted);
    stroke-width: 2;
  }

  .ob-arc {
    fill: none;
    stroke: var(--accent);
    stroke-width: 2;
    stroke-linecap: round;
    transition: stroke-dashoffset 200ms linear;
  }

  .ob-count {
    position: relative;
    font-size: calc(10px * var(--text-scale));
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    color: var(--text-primary);
  }

  .ob-spin { animation: ob-spin 0.8s linear infinite; }

  @keyframes ob-spin { to { transform: rotate(360deg); } }

  .ob-text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .ob-state {
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }

  .ob-subject,
  .ob-error {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-secondary);
  }

  .ob-error { color: var(--color-error); }

  .ob-note {
    font-size: calc(11.5px * var(--text-scale));
    color: var(--text-tertiary);
  }

  .ob-note.warn { color: var(--color-warning); }

  .ob-wrap { line-height: 1.4; }

  .ob-btn {
    flex-shrink: 0;
    height: 26px;
    padding: 0 12px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: calc(12px * var(--text-scale));
    font-weight: 600;
    cursor: pointer;
  }

  .ob-btn:hover:not(:disabled) {
    border-color: var(--accent);
    background: var(--accent-dim);
    color: var(--accent);
  }

  .ob-btn:disabled { opacity: 0.6; cursor: default; }

  .ob-x {
    display: flex;
    flex-shrink: 0;
    padding: 3px;
    border: none;
    border-radius: 4px;
    background: none;
    color: var(--text-tertiary);
    cursor: pointer;
  }

  .ob-x:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  @media (prefers-reduced-motion: reduce) {
    .ob { animation: none; }
    .ob-arc { transition: none; }
  }
</style>

<script lang="ts">
  // Before editing or deleting an occurrence (this one, this and the
  // following ones, or the series), or cancelling a meeting (with a note).
  import Modal from '../ui/Modal.svelte';
  import { eventEditor } from '$lib/stores/eventEditor.svelte';
  import { eventTitle } from '$lib/calendar/eventStyle';
  import type { EditScope } from '$lib/api';

  const ask = $derived(eventEditor.ask!);
  const e = $derived(ask.event);
  const inSeries = $derived(!!e.series_id && e.kind !== 'series_master');
  /** Deleting a meeting you organise cancels it for the attendees. */
  const cancels = $derived(ask.kind === 'delete' && e.is_organizer && e.attendees.length > 0);
  const title = $derived(
    ask.kind === 'edit' ? 'Edit a repeating event'
      : cancels ? (inSeries ? 'Cancel a repeating meeting' : 'Cancel the meeting')
      : 'Delete a repeating event',
  );

  let scope = $state<EditScope>('occurrence');
  let note = $state('');

  const SCOPES: { value: EditScope; label: string }[] = [
    { value: 'occurrence', label: 'This event' },
    { value: 'following', label: 'This and the following events' },
    { value: 'series', label: 'All events in the series' },
  ];

  function go() {
    if (ask.kind === 'edit') eventEditor.edit(e, scope);
    else eventEditor.remove(e, scope, cancels ? note : null);
  }
</script>

<Modal open {title} onclose={() => (eventEditor.ask = null)}>
  {#snippet body()}
    <p class="ask-text"><strong>{eventTitle(e)}</strong></p>
    {#if inSeries}
      <div class="ask-scopes" role="radiogroup" aria-label="Which events">
        {#each SCOPES as s (s.value)}
          <label>
            <input type="radio" name="scope" value={s.value} checked={scope === s.value} onchange={() => (scope = s.value)} />
            {s.label}
          </label>
        {/each}
      </div>
    {/if}
    {#if cancels}
      <p class="ask-text">
        The {e.attendees.length === 1 ? 'attendee gets' : `${e.attendees.length} attendees get`} a cancellation.
      </p>
      <!-- svelte-ignore a11y_autofocus -->
      <textarea class="ask-note" placeholder="Add a note (optional)" aria-label="Note to the attendees" bind:value={note} autofocus></textarea>
    {/if}
  {/snippet}
  {#snippet footer()}
    <button class="ask-btn" onclick={() => (eventEditor.ask = null)}>Keep it</button>
    <button class="ask-btn" class:primary={ask.kind === 'edit'} class:danger={ask.kind === 'delete'} onclick={go}>
      {ask.kind === 'edit' ? 'Edit' : cancels ? 'Send the cancellation' : 'Delete'}
    </button>
  {/snippet}
</Modal>

<style>
  .ask-text {
    margin: 0 0 10px;
    font-size: calc(13px * var(--text-scale));
    line-height: 1.5;
    color: var(--text-primary);
  }

  .ask-scopes {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-bottom: 12px;
    font-size: calc(13px * var(--text-scale));
  }

  .ask-scopes label {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .ask-note {
    width: 100%;
    min-height: 72px;
    padding: 8px 10px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: calc(13px * var(--text-scale));
    resize: vertical;
  }

  .ask-btn {
    height: 30px;
    padding: 0 14px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: calc(13px * var(--text-scale));
    cursor: pointer;
  }

  .ask-btn:hover {
    background: var(--bg-overlay);
  }

  .ask-btn.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
  }

  .ask-btn.danger {
    background: var(--color-error);
    border-color: var(--color-error);
    color: #fff;
    font-weight: 600;
  }
</style>

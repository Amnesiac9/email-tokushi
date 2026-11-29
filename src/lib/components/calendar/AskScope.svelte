<script lang="ts">
  // Before editing or deleting an occurrence (this one or the series), or
  // deleting a meeting (attendees get a cancellation).
  import Modal from '../ui/Modal.svelte';
  import { eventEditor } from '$lib/stores/eventEditor.svelte';
  import { eventTitle } from '$lib/calendar/eventStyle';

  const ask = $derived(eventEditor.ask!);
  const e = $derived(ask.event);
  const inSeries = $derived(!!e.series_id && e.kind !== 'series_master');
  const meeting = $derived(e.attendees.length > 0);
  const title = $derived(ask.kind === 'edit' ? 'Edit a repeating event' : meeting ? 'Cancel the meeting' : 'Delete a repeating event');

  function choose(scope: 'occurrence' | 'series') {
    if (ask.kind === 'edit') eventEditor.edit(e, scope);
    else eventEditor.remove(e, scope);
  }
</script>

<Modal open {title} onclose={() => (eventEditor.ask = null)}>
  {#snippet body()}
    <p class="ask-text">
      <strong>{eventTitle(e)}</strong>
      {#if ask.kind === 'delete' && meeting}
        <br />The {e.attendees.length === 1 ? 'attendee gets' : `${e.attendees.length} attendees get`} a cancellation.
      {/if}
    </p>
  {/snippet}
  {#snippet footer()}
    <button class="ask-btn" onclick={() => (eventEditor.ask = null)}>Keep it</button>
    {#if inSeries}
      <button class="ask-btn" class:danger={ask.kind === 'delete'} onclick={() => choose('occurrence')}>
        {ask.kind === 'edit' ? 'This event' : 'Delete this event'}
      </button>
      <button class="ask-btn" class:primary={ask.kind === 'edit'} class:danger={ask.kind === 'delete'} onclick={() => choose('series')}>
        {ask.kind === 'edit' ? 'The whole series' : 'Delete the series'}
      </button>
    {:else}
      <button class="ask-btn danger" onclick={() => choose('occurrence')}>{meeting ? 'Cancel the meeting' : 'Delete'}</button>
    {/if}
  {/snippet}
</Modal>

<style>
  .ask-text {
    margin: 0;
    font-size: 13px;
    line-height: 1.5;
    color: var(--text-primary);
  }

  .ask-btn {
    height: 30px;
    padding: 0 14px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: 13px;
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
    color: var(--color-error);
  }
</style>

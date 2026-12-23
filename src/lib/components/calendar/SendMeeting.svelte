<script lang="ts">
  // Before saving a meeting emails its attendees: who gets what, and when it
  // is.  Send isn't focused, so Enter straight after opening does nothing.
  import Modal from '../ui/Modal.svelte';
  import { draftRange, eventEditor } from '$lib/stores/eventEditor.svelte';
  import { addDays, formatTime, sameDay } from '$lib/calendar/dates';
  import type { Invitee } from '$lib/api';

  const form = $derived(eventEditor.form!);
  const draft = $derived(form.draft);
  const people = $derived(eventEditor.recipients);

  const title = $derived(!form.event ? 'Send the invitation?' : people.invited.length ? 'Send the changes?' : 'Send the cancellation?');

  const when = $derived.by(() => {
    const { start, end } = draftRange(draft);
    const day = (d: Date) => d.toLocaleDateString([], { weekday: 'long', month: 'long', day: 'numeric' });
    if (draft.allDay) {
      const last = addDays(end, -1);
      return sameDay(start, last) ? `${day(start)} · All day` : `${day(start)} – ${day(last)}`;
    }
    return sameDay(start, end)
      ? `${day(start)} · ${formatTime(start)} – ${formatTime(end)}`
      : `${day(start)} ${formatTime(start)} – ${day(end)} ${formatTime(end)}`;
  });

  const SHOWN = 5;
  function names(list: Invitee[]): string {
    const shown = list.slice(0, SHOWN).map(p => (p.name && p.name !== p.address ? `${p.name} <${p.address}>` : p.address));
    return shown.join(', ') + (list.length > SHOWN ? ` and ${list.length - SHOWN} more` : '');
  }

  const cancel = () => (eventEditor.confirming = false);
</script>

<Modal open {title} onclose={cancel}>
  {#snippet body()}
    <p class="sm-text"><strong>{draft.title.trim() || '(No title)'}</strong><br /><span class="sm-when">{when}</span></p>
    {#if people.invited.length}
      <p class="sm-text">{form.event ? 'Changes go to' : 'Invitation goes to'} {names(people.invited)}.</p>
    {/if}
    {#if people.removed.length}
      <p class="sm-text">Cancellation goes to {names(people.removed)}.</p>
    {/if}
  {/snippet}
  {#snippet footer()}
    <button class="sm-btn" onclick={cancel}>Keep editing</button>
    <button class="sm-btn primary" onclick={() => { cancel(); eventEditor.save('form'); }}>Send</button>
  {/snippet}
</Modal>

<style>
  .sm-text {
    margin: 0 0 10px;
    font-size: 13px;
    line-height: 1.5;
    color: var(--text-primary);
    overflow-wrap: anywhere;
  }

  .sm-when {
    color: var(--text-secondary);
  }

  .sm-btn {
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

  .sm-btn:hover {
    background: var(--bg-overlay);
  }

  .sm-btn.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
  }
</style>

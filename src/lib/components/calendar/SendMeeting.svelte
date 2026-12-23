<script lang="ts">
  // Before saving a meeting (the form's, or one dragged to another time)
  // emails its attendees: who gets what, and when it is.  Send isn't focused, so Enter straight after opening does nothing.
  import Modal from '../ui/Modal.svelte';
  import { draftRange, eventEditor, type EventDraft } from '$lib/stores/eventEditor.svelte';
  import { addDays, describeWhen, formatTime, sameDay } from '$lib/calendar/dates';
  import type { Invitee } from '$lib/api';

  const move = $derived(eventEditor.moving);
  const form = $derived(eventEditor.form);
  const people = $derived(
    move ? { invited: eventEditor.others(move.event.attendees, move.event.account_id), removed: [] } : eventEditor.recipients,
  );
  const changes = $derived(!!move || !!form?.event);
  const name = $derived((move ? move.event.title : form?.draft.title ?? '').trim() || '(No title)');
  const when = $derived(move ? describeWhen(move.moved) : form ? draftWhen(form.draft) : '');

  const title = $derived(!changes ? 'Send the invitation?' : people.invited.length ? 'Send the changes?' : 'Send the cancellation?');

  function draftWhen(draft: EventDraft): string {
    const { start, end } = draftRange(draft);
    const day = (d: Date) => d.toLocaleDateString([], { weekday: 'long', month: 'long', day: 'numeric' });
    if (draft.allDay) {
      const last = addDays(end, -1);
      return sameDay(start, last) ? `${day(start)} · All day` : `${day(start)} – ${day(last)}`;
    }
    return sameDay(start, end)
      ? `${day(start)} · ${formatTime(start)} – ${formatTime(end)}`
      : `${day(start)} ${formatTime(start)} – ${day(end)} ${formatTime(end)}`;
  }

  const SHOWN = 5;
  function names(list: Invitee[]): string {
    const shown = list.slice(0, SHOWN).map(p => (p.name && p.name !== p.address ? `${p.name} <${p.address}>` : p.address));
    return shown.join(', ') + (list.length > SHOWN ? ` and ${list.length - SHOWN} more` : '');
  }

  function cancel() {
    if (move) eventEditor.cancelMove();
    else eventEditor.confirming = false;
  }

  function send() {
    if (move) {
      eventEditor.confirmMove();
    } else {
      eventEditor.confirming = false;
      eventEditor.save('form');
    }
  }
</script>

<Modal open {title} onclose={cancel}>
  {#snippet body()}
    <p class="sm-text"><strong>{name}</strong><br />{#if move}<span class="sm-when sm-was">{describeWhen(move.event)}</span><br />{/if}<span class="sm-when">{when}</span></p>
    {#if people.invited.length}
      <p class="sm-text">{changes ? 'Changes go to' : 'Invitation goes to'} {names(people.invited)}.</p>
    {/if}
    {#if people.removed.length}
      <p class="sm-text">Cancellation goes to {names(people.removed)}.</p>
    {/if}
  {/snippet}
  {#snippet footer()}
    <button class="sm-btn" onclick={cancel}>{move ? 'Put it back' : 'Keep editing'}</button>
    <button class="sm-btn primary" onclick={send}>Send</button>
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

  .sm-was {
    text-decoration: line-through;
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

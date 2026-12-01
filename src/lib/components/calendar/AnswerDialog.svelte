<script lang="ts">
  // Answer an invitation with a note, without telling the organizer, with
  // another time to suggest, or for the whole series.
  import Modal from '../ui/Modal.svelte';
  import DateField from './fields/DateField.svelte';
  import TimeField from './fields/TimeField.svelte';
  import { eventEditor } from '$lib/stores/eventEditor.svelte';
  import { eventTitle } from '$lib/calendar/eventStyle';
  import { describeWhen } from '$lib/calendar/dates';
  import { localZone, wallTime, zonedInstant } from '$lib/calendar/zones';
  import type { Rsvp } from '$lib/api';

  const a = $derived(eventEditor.answer!);
  const e = $derived(a.event);
  // An emailed invitation is answered as it came (the series or one occurrence).
  const inSeries = $derived(!!e.series_id && a.messageId === null);
  const zone = localZone();

  const RESPONSES: { value: Rsvp; label: string }[] = [
    { value: 'accept', label: 'Accept' },
    { value: 'tentative', label: 'Tentative' },
    { value: 'decline', label: 'Decline' },
  ];

  // The proposed time, as wall time here.
  const startWall = $derived(wallTime(new Date(a.rsvp.proposed_start ?? e.start), zone));
  const endWall = $derived(wallTime(new Date(a.rsvp.proposed_end ?? e.end), zone));
  function setProposal(start: { date: string; time: string }, end: { date: string; time: string }) {
    let s = zonedInstant(start.date, start.time, zone);
    let en = zonedInstant(end.date, end.time, zone);
    if (en <= s) en = new Date(s.getTime() + (new Date(e.end).getTime() - new Date(e.start).getTime()));
    a.rsvp.proposed_start = s.toISOString();
    a.rsvp.proposed_end = en.toISOString();
  }
  function setStart(part: { date?: string; time?: string }) {
    const length = new Date(a.rsvp.proposed_end ?? e.end).getTime() - new Date(a.rsvp.proposed_start ?? e.start).getTime();
    const start = { ...startWall, ...part };
    const s = zonedInstant(start.date, start.time, zone);
    setProposal(start, wallTime(new Date(s.getTime() + length), zone));
  }

  const canPropose = $derived(a.rsvp.response !== 'accept');
</script>

<Modal open title="Answer the invitation" onclose={() => (eventEditor.answer = null)}>
  {#snippet body()}
    <p class="an-title"><strong>{eventTitle(e)}</strong><br /><span class="an-when">{describeWhen(e)}</span></p>
    <div class="an-responses" role="radiogroup" aria-label="Answer">
      {#each RESPONSES as r (r.value)}
        <label class:on={a.rsvp.response === r.value}>
          <input type="radio" name="rsvp" checked={a.rsvp.response === r.value} onchange={() => (a.rsvp.response = r.value)} />
          {r.label}
        </label>
      {/each}
    </div>
    {#if inSeries}
      <label class="an-check">
        <input type="checkbox" bind:checked={a.series} /> Answer for every event in the series
      </label>
    {/if}
    <!-- svelte-ignore a11y_autofocus -->
    <textarea class="an-note" placeholder="Add a note for the organizer (optional)" aria-label="Note" bind:value={a.rsvp.comment} autofocus></textarea>
    {#if canPropose}
      <label class="an-check">
        <input type="checkbox" checked={a.propose} onchange={(ev) => {
          a.propose = (ev.target as HTMLInputElement).checked;
          if (a.propose && !a.rsvp.proposed_start) { a.rsvp.proposed_start = e.start; a.rsvp.proposed_end = e.end; }
        }} />
        Propose a new time
      </label>
      {#if a.propose}
        <div class="an-time">
          <DateField label="Proposed date" value={startWall.date} onchange={(v) => setStart({ date: v })} />
          <TimeField label="Proposed start" value={startWall.time} onchange={(v) => setStart({ time: v })} />
          <span>to</span>
          <TimeField label="Proposed end" value={endWall.time} onchange={(v) => setProposal(startWall, { date: endWall.date, time: v })} />
        </div>
      {/if}
    {/if}
    <label class="an-check" class:dim={a.propose && canPropose}>
      <input type="checkbox" bind:checked={a.rsvp.send} disabled={a.propose && canPropose} /> Send the answer to the organizer
    </label>
    {#if a.error}<p class="an-error" role="alert">{a.error}</p>{/if}
  {/snippet}
  {#snippet footer()}
    <button class="an-btn" onclick={() => (eventEditor.answer = null)}>Cancel</button>
    <button class="an-btn primary" disabled={a.saving} onclick={() => eventEditor.submitAnswer()}>
      {a.saving ? 'Sending…' : a.rsvp.send || a.propose ? 'Send' : 'Save'}
    </button>
  {/snippet}
</Modal>

<style>
  .an-title {
    margin: 0 0 12px;
    font-size: calc(13px * var(--text-scale));
    line-height: 1.5;
  }

  .an-when {
    color: var(--text-secondary);
  }

  .an-responses {
    display: flex;
    gap: 6px;
    margin-bottom: 12px;
  }

  .an-responses label {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    height: 30px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    font-size: calc(13px * var(--text-scale));
    cursor: pointer;
  }

  .an-responses label.on {
    border-color: var(--accent);
    background: var(--accent-dim);
    color: var(--accent);
    font-weight: 600;
  }

  .an-responses input {
    display: none;
  }

  .an-check {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 10px 0;
    font-size: calc(13px * var(--text-scale));
  }

  .an-check.dim {
    color: var(--text-tertiary);
  }

  .an-note {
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

  .an-time {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    font-size: calc(13px * var(--text-scale));
    color: var(--text-tertiary);
  }

  .an-error {
    margin: 8px 0 0;
    color: var(--color-error);
    font-size: calc(12.5px * var(--text-scale));
  }

  .an-btn {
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

  .an-btn.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
  }

  .an-btn:disabled {
    opacity: 0.6;
  }
</style>

<script lang="ts">
  // Import events from a calendar file (.ics): what's in it, and the
  // calendar to add them to.
  import Modal from '../ui/Modal.svelte';
  import Icon from '../ui/Icon.svelte';
  import type { CalendarEvent, EventInput } from '$lib/api';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { calendarStore } from '$lib/stores/calendar.svelte';
  import { eventEditor } from '$lib/stores/eventEditor.svelte';
  import { importStore } from '$lib/stores/importEvents.svelte';
  import { describeWhen } from '$lib/calendar/dates';

  /** Events listed before "and N more". */
  const SHOWN = 6;

  const s = $derived(importStore.state!);
  const count = $derived(s.events?.length ?? 0);
  const groups = $derived(
    accountStore.accounts
      .map(a => ({ account: a, calendars: eventEditor.writable().filter(c => c.account_id === a.id) }))
      .filter(g => g.calendars.length > 0),
  );
  const chosen = $derived(calendarStore.calendars.find(c => `${c.account_id}/${c.id}` === s.calendar));

  const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

  /** When an event is, as the calendar describes it. */
  function when(e: EventInput): string {
    const floating = (d: string) => (e.all_day ? `${d}T00:00:00Z` : d);
    const asEvent = { ...e, start: floating(e.start), end: floating(e.end) } as unknown as CalendarEvent;
    return describeWhen(asEvent) + (e.recurrence ? ' · Repeats' : '');
  }

  const summary = $derived.by(() => {
    const r = s.result;
    if (!r) return '';
    const parts = [r.added > 0 ? `Added ${plural(r.added, 'event', 'events')}.` : 'Nothing was added.'];
    if (r.skipped > 0) parts.push(`${plural(r.skipped, 'was', 'were')} already in the calendar.`);
    if (r.failed.length > 0) parts.push(`${r.failed.length} couldn't be added:`);
    return parts.join(' ');
  });
</script>

<Modal open title="Import events" onclose={() => importStore.close()}>
  {#snippet body()}
    <p class="im-file"><Icon name="calendar" size={13} /> <span>{s.name}</span></p>
    {#if s.result}
      <p class="im-text">{summary}</p>
      {#if s.result.failed.length > 0}
        <ul class="im-failed">
          {#each s.result.failed as f, i (i)}<li>{f}</li>{/each}
        </ul>
      {/if}
    {:else if s.events === null && !s.error}
      <p class="im-muted">Reading the file…</p>
    {:else if s.events}
      <ul class="im-list">
        {#each s.events.slice(0, SHOWN) as e, i (i)}
          <li>
            <span class="im-title">{e.title.trim() || '(No title)'}</span>
            <span class="im-when">{when(e)}</span>
          </li>
        {/each}
      </ul>
      {#if count > SHOWN}<p class="im-muted">and {count - SHOWN} more</p>{/if}
      {#if groups.length === 0}
        <p class="im-error">None of your accounts has a calendar Tokushi can add events to.</p>
      {:else}
        <label class="im-label" for="import-calendar">Add to</label>
        <div class="im-pick">
          <select id="import-calendar" class="im-select" bind:value={s.calendar} disabled={s.busy}>
            {#each groups as g (g.account.id)}
              <optgroup label={accountStore.name(g.account)}>
                {#each g.calendars as c (c.id)}
                  <option value={`${c.account_id}/${c.id}`}>{c.name}</option>
                {/each}
              </optgroup>
            {/each}
          </select>
          {#if chosen}<span class="im-swatch" style:--cal={calendarStore.colorOf(chosen)}></span>{/if}
        </div>
        <p class="im-muted">Events already in that calendar are skipped, and nobody is invited.</p>
      {/if}
    {/if}
    {#if s.error}<p class="im-error" role="alert">{s.error}</p>{/if}
  {/snippet}
  {#snippet footer()}
    {#if s.result}
      <button class="im-btn" onclick={() => importStore.close()}>Close</button>
      {#if s.result.added > 0}
        <button class="im-btn primary" onclick={() => importStore.show()}>Show in calendar</button>
      {/if}
    {:else}
      <button class="im-btn" onclick={() => importStore.close()}>Cancel</button>
      {#if count === 1}
        <button class="im-btn" disabled={s.busy || !s.calendar} onclick={() => importStore.edit()}>Edit first</button>
      {/if}
      <button class="im-btn primary" disabled={count === 0 || s.busy || !s.calendar} onclick={() => importStore.run()}>
        {s.busy ? 'Adding…' : count <= 1 ? 'Add event' : `Add ${count} events`}
      </button>
    {/if}
  {/snippet}
</Modal>

<style>
  .im-file {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0 0 10px;
    font-size: 12.5px;
    color: var(--text-secondary);
  }

  .im-file span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .im-text {
    margin: 0;
    font-size: 13px;
    line-height: 1.5;
  }

  .im-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0 0 6px;
    padding: 0;
    list-style: none;
  }

  .im-list li {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }

  .im-title {
    font-size: 13px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .im-when,
  .im-muted {
    font-size: 12px;
    color: var(--text-tertiary);
  }

  .im-muted {
    margin: 6px 0 0;
  }

  .im-label {
    display: block;
    margin: 14px 0 6px;
    font-size: 12px;
    color: var(--text-secondary);
  }

  .im-pick {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .im-select {
    flex: 1;
    min-width: 0;
    height: 32px;
    padding: 0 8px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: 13px;
  }

  .im-swatch {
    width: 12px;
    height: 12px;
    flex-shrink: 0;
    border-radius: 3px;
    background: var(--cal);
  }

  .im-failed {
    margin: 8px 0 0;
    padding-left: 18px;
    font-size: 12px;
    color: var(--text-secondary);
  }

  .im-error {
    margin: 10px 0 0;
    font-size: 12.5px;
    color: var(--color-error);
  }

  .im-btn {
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

  .im-btn.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
  }

  .im-btn:disabled {
    opacity: 0.6;
    cursor: default;
  }
</style>

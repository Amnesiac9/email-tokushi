<script lang="ts">
  // Everyone's busy times on the meeting's day, in half hours; click a slot
  // to move the meeting there (it keeps its length).
  import Icon from '../ui/Icon.svelte';
  import { api, errorMessage, type FreeBusy, type Invitee } from '$lib/api';
  import { addDays, formatHour, formatTime } from '$lib/calendar/dates';

  let { accountId, me, attendees, start, end, onpick }: {
    accountId: string;
    /** Your address (your own calendar's row). */
    me:        string;
    attendees: Invitee[];
    start:     Date;
    end:       Date;
    /** A new start (same length). */
    onpick:    (start: Date) => void;
  } = $props();

  /** Hours shown: the working day with some room either side. */
  const FROM_HOUR = 7;
  const TO_HOUR = 20;
  const SLOT = 30;
  const slots = Array.from({ length: ((TO_HOUR - FROM_HOUR) * 60) / SLOT }, (_, i) => i);

  const day = $derived(new Date(start.getFullYear(), start.getMonth(), start.getDate()));
  const people = $derived([{ name: 'You', address: me }, ...attendees.filter(a => a.address.toLowerCase() !== me.toLowerCase())]);
  const addresses = $derived(people.map(p => p.address));

  let schedules = $state<FreeBusy[]>([]);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let ticket = 0;

  $effect(() => {
    const key = `${day.getTime()}|${addresses.join(',')}|${accountId}`;
    void key;
    const mine = ++ticket;
    const from = new Date(day);
    const to = addDays(day, 1);
    loading = true;
    error = null;
    api
      .getFreeBusy(accountId, addresses, from.toISOString(), to.toISOString())
      .then(s => { if (mine === ticket) schedules = s; })
      .catch(e => { if (mine === ticket) error = errorMessage(e); })
      .finally(() => { if (mine === ticket) loading = false; });
  });

  const slotStart = (i: number) => new Date(day.getFullYear(), day.getMonth(), day.getDate(), FROM_HOUR, i * SLOT);
  const span = (from: Date, to: Date) => {
    const base = slotStart(0).getTime();
    const total = (TO_HOUR - FROM_HOUR) * 3_600_000;
    const left = Math.max(0, (from.getTime() - base) / total);
    const right = Math.min(1, (to.getTime() - base) / total);
    return right > left ? { left: left * 100, width: (right - left) * 100 } : null;
  };

  const meeting = $derived(span(start, end));
  const scheduleOf = (address: string) => schedules.find(s => s.address.toLowerCase() === address.toLowerCase());

  /** Who's busy during the meeting. */
  const clashes = $derived(
    people.filter(p =>
      scheduleOf(p.address)?.busy.some(b => new Date(b.start) < end && new Date(b.end) > start),
    ),
  );

  function pick(i: number) {
    onpick(slotStart(i));
  }

  function shiftDay(by: number) {
    onpick(addDays(start, by));
  }
</script>

<div class="assistant">
  <div class="a-head">
    <button class="a-step" aria-label="Previous day" onclick={() => shiftDay(-1)}><Icon name="chevronLeft" size={14} /></button>
    <span class="a-day">{day.toLocaleDateString([], { weekday: 'long', month: 'long', day: 'numeric' })}</span>
    <button class="a-step" aria-label="Next day" onclick={() => shiftDay(1)}><Icon name="chevronRight" size={14} /></button>
    <span class="a-status">
      {#if loading}Loading…
      {:else if error}<span class="a-error" title={error}>Free/busy unavailable</span>
      {:else if clashes.length === 0}<span class="a-ok">Everyone's free at {formatTime(start)}</span>
      {:else}<span class="a-warn">{clashes.map(c => c.name || c.address).join(', ')} {clashes.length === 1 ? 'is' : 'are'} busy</span>
      {/if}
    </span>
  </div>

  <div class="a-grid">
    <div class="a-names">
      <div class="a-hours-spacer"></div>
      {#each people as p (p.address)}
        <div class="a-name" title={p.address}>{p.name || p.address}</div>
      {/each}
    </div>
    <div class="a-scroll">
      <div class="a-track">
        <div class="a-hours">
          {#each slots as i (i)}
            {#if i % 2 === 0}<span class="a-hour" style:left="{(i / slots.length) * 100}%">{formatHour(FROM_HOUR + i / 2)}</span>{/if}
          {/each}
        </div>
        {#each people as p (p.address)}
          {@const s = scheduleOf(p.address)}
          <div class="a-row" class:unknown={!!s?.error}>
            {#each s?.busy ?? [] as b (b.start)}
              {@const r = span(new Date(b.start), new Date(b.end))}
              {#if r}
                <span class="a-busy a-{b.status}" style:left="{r.left}%" style:width="{r.width}%"></span>
              {/if}
            {/each}
            {#if s?.error}<span class="a-unknown">{s.error}</span>{/if}
          </div>
        {/each}
        <div class="a-slots">
          {#each slots as i (i)}
            <button class="a-slot" aria-label="Start at {formatTime(slotStart(i))}" title={formatTime(slotStart(i))} onclick={() => pick(i)}></button>
          {/each}
        </div>
        {#if meeting}
          <div class="a-meeting" style:left="{meeting.left}%" style:width="{meeting.width}%"></div>
        {/if}
      </div>
    </div>
  </div>
</div>

<style>
  .assistant {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 12px;
    border-radius: 8px;
    background: var(--bg-inset);
    font-size: calc(12px * var(--text-scale));
  }

  .a-head {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .a-step {
    width: 24px;
    height: 24px;
    display: flex;
    align-items: center;
    justify-content: center;
    border: none;
    border-radius: 5px;
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .a-step:hover {
    background: var(--bg-overlay);
  }

  .a-day {
    font-weight: 600;
    color: var(--text-primary);
  }

  .a-status {
    margin-left: auto;
    color: var(--text-tertiary);
  }

  .a-ok { color: var(--color-success); }
  .a-warn { color: var(--color-warning); }
  .a-error { color: var(--text-tertiary); }

  .a-grid {
    display: grid;
    grid-template-columns: 140px minmax(0, 1fr);
  }

  .a-names {
    display: flex;
    flex-direction: column;
  }

  .a-hours-spacer {
    height: 20px;
  }

  .a-name {
    height: 26px;
    line-height: calc(26px * var(--text-scale));
    padding-right: 8px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-primary);
  }

  .a-scroll {
    overflow-x: auto;
  }

  .a-track {
    position: relative;
    min-width: 640px;
  }

  .a-hours {
    position: relative;
    height: 20px;
  }

  .a-hour {
    position: absolute;
    top: 2px;
    transform: translateX(-2px);
    color: var(--text-tertiary);
    font-size: calc(10.5px * var(--text-scale));
    white-space: nowrap;
  }

  .a-row {
    position: relative;
    height: 26px;
    border-top: 1px solid var(--border-subtle);
    background-image: repeating-linear-gradient(
      to right,
      var(--border-subtle) 0 1px,
      transparent 1px calc(100% / 26)
    );
  }

  .a-row.unknown {
    background-color: color-mix(in srgb, var(--text-tertiary) 8%, transparent);
  }

  .a-busy {
    position: absolute;
    top: 4px;
    bottom: 4px;
    border-radius: 3px;
    background: color-mix(in srgb, var(--color-unread) 55%, transparent);
  }

  .a-busy.a-tentative {
    background: repeating-linear-gradient(135deg, transparent 0 3px, color-mix(in srgb, var(--color-unread) 55%, transparent) 3px 6px);
  }

  .a-busy.a-away {
    background: color-mix(in srgb, #8b5fc9 60%, transparent);
  }

  .a-unknown {
    position: absolute;
    left: 6px;
    top: 5px;
    font-size: calc(11px * var(--text-scale));
    color: var(--text-tertiary);
  }

  .a-slots {
    position: absolute;
    inset: 20px 0 0 0;
    display: grid;
    grid-template-columns: repeat(26, 1fr);
  }

  .a-slot {
    border: none;
    background: transparent;
    cursor: pointer;
  }

  .a-slot:hover {
    background: color-mix(in srgb, var(--accent) 12%, transparent);
  }

  .a-meeting {
    position: absolute;
    top: 20px;
    bottom: 0;
    border: 2px solid var(--accent);
    border-radius: 4px;
    background: color-mix(in srgb, var(--accent) 10%, transparent);
    pointer-events: none;
  }
</style>

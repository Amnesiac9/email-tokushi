<script lang="ts">
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { clock } from '$lib/stores/clock.svelte';
  // Send later: quick times or a date and time.  With `scheduled`, the same
  // panel manages a waiting message (send now, edit, change the time).
  // Says who sends it: Outlook holds scheduled mail on its server; other
  // accounts' mail goes only while Tokushi is running.
  import { onMount, onDestroy } from 'svelte';
  import Icon from '$lib/components/ui/Icon.svelte';
  import DateField from '$lib/components/calendar/fields/DateField.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { whenLabel, type Outgoing } from '$lib/stores/outbox.svelte';

  let {
    anchorEl,
    accountId,
    scheduled = null,
    onpick,
    onsendnow,
    onedit,
    onclose,
  }: {
    anchorEl:   HTMLElement;
    accountId:  string;
    /** A waiting message to manage (else this picks a time for the open draft). */
    scheduled?: Outgoing | null;
    onpick:     (at: Date) => void;
    onsendnow?: () => void;
    onedit?:    () => void;
    onclose:    () => void;
  } = $props();

  // Wider with larger text (Appearance → Text size).
  const WIDTH = $derived(Math.round(300 * settingsStore.general.textScale));
  const pad = (n: number) => String(n).padStart(2, '0');
  const dayText = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;

  function at(daysAhead: number, hour: number): Date {
    const d = new Date();
    d.setDate(d.getDate() + daysAhead);
    d.setHours(hour, 0, 0, 0);
    return d;
  }

  /** Quick choices, like Outlook's. */
  const choices = (() => {
    const list = [
      { label: 'Tomorrow morning', at: at(1, 8) },
      { label: 'Tomorrow afternoon', at: at(1, 13) },
    ];
    const toMonday = ((8 - new Date().getDay()) % 7) || 7;
    if (toMonday > 1) list.push({ label: 'Monday morning', at: at(toMonday, 8) });
    return list;
  })();

  function short(d: Date): string {
    return `${d.toLocaleDateString([], { weekday: 'short' })} ${d.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}`;
  }

  // A date and time of your own (starts at the current time, or tomorrow 8:00).
  function initial(): Date {
    return scheduled ? new Date(scheduled.item.send_at) : at(1, 8);
  }
  const start = initial();
  let day  = $state(dayText(start));
  /** The time as typed: any minute ("8:07", "8:07 pm", "20:07", "807"). */
  let timeText = $state(clockText(start.getHours() * 60 + start.getMinutes()));
  const minutes = $derived(parseClock(timeText));
  const custom = $derived.by(() => {
    if (minutes === null) return null;
    const [y, m, d] = day.split('-').map(Number);
    return new Date(y, m - 1, d, Math.floor(minutes / 60), minutes % 60);
  });
  /** Kept current while the panel is open, for "that time has passed". */
  let now = $state(Date.now());
  const customPast = $derived(!!custom && custom.getTime() <= now);

  /** Minutes after midnight in the locale's format ("8:07 AM", "20:07"). */
  function clockText(total: number): string {
    return new Date(2000, 0, 1, Math.floor(total / 60), total % 60).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  }

  /** A typed time of day as minutes after midnight, or null. */
  function parseClock(text: string): number | null {
    const t = text.trim().toLowerCase().replace(/\./g, '').replace(/\s+/g, ' ');
    const m = t.match(/^(\d{1,2})(?:[:h]?(\d{2}))? ?(am|pm|a|p)?$/);
    if (!m) return null;
    let h = Number(m[1]);
    const min = m[2] ? Number(m[2]) : 0;
    if (min > 59) return null;
    if (m[3]) {
      if (h < 1 || h > 12) return null;
      h = (h % 12) + (m[3].startsWith('p') ? 12 : 0);
    } else if (h > 23) {
      return null;
    }
    return h * 60 + min;
  }

  /** Arrow keys move the time a minute (Shift: 15 minutes). */
  function onTimeKeydown(e: KeyboardEvent) {
    if (e.key === 'Enter' && custom && !customPast) {
      e.preventDefault();
      pick(custom);
      return;
    }
    if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return;
    e.preventDefault();
    const step = (e.shiftKey ? 15 : 1) * (e.key === 'ArrowUp' ? 1 : -1);
    timeText = clockText((((minutes ?? 0) + step) % 1440 + 1440) % 1440);
  }

  const outlook = $derived(accountStore.accounts.find(a => a.id === accountId)?.provider === 'outlook');
  const note = $derived.by(() => {
    if (scheduled?.item.on_server) return 'Outlook holds it and sends it then, even if Tokushi is closed.';
    if (outlook && scheduled) {
      return "It isn't with Outlook yet (Tokushi keeps trying), so for now Tokushi sends it, if it's running then.";
    }
    if (outlook) return 'Outlook holds it and sends it then, even if Tokushi is closed.';
    return "Tokushi sends it then, so it has to be running (in the tray is fine). If it's closed, it goes the next time you open Tokushi.";
  });

  function pick(d: Date) {
    onpick(d);
    onclose();
  }

  // ── Popover position (below the anchor, or above when there's no room) ──

  let panelEl = $state<HTMLDivElement | null>(null);
  let pos     = $state({ top: 0, left: 0 });
  /** Placed above the anchor (the date's month then opens upwards too). */
  let above   = $state(false);

  function reposition() {
    const rect = anchorEl.getBoundingClientRect();
    const left = Math.max(8, Math.min(rect.right - WIDTH, window.innerWidth - WIDTH - 8));
    let top = rect.bottom + 4;
    const height = panelEl?.offsetHeight ?? 0;
    above = top + height > window.innerHeight - 8;
    if (above) top = Math.max(8, rect.top - height - 4);
    pos = { top, left };
  }

  function onDocMousedown(e: MouseEvent) {
    if (panelEl && !panelEl.contains(e.target as Node) && !anchorEl.contains(e.target as Node)) onclose();
  }

  function onDocKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    }
  }

  onMount(() => {
    ticker = setInterval(() => (now = Date.now()), 15_000);
    reposition();
    requestAnimationFrame(reposition);
    document.addEventListener('mousedown', onDocMousedown);
    document.addEventListener('keydown', onDocKeydown, true);
  });

  let ticker: ReturnType<typeof setInterval> | undefined;

  onDestroy(() => {
    clearInterval(ticker);
    document.removeEventListener('mousedown', onDocMousedown);
    document.removeEventListener('keydown', onDocKeydown, true);
  });
</script>

<div
  class="send-later"
  bind:this={panelEl}
  style:top="{pos.top}px"
  style:left="{pos.left}px"
  style:width="{WIDTH}px"
  role="dialog"
  aria-label={scheduled ? 'Scheduled message' : 'Send later'}
>
  {#if scheduled}
    <div class="sl-current">
      <Icon name="clock" size={14} />
      <div>
        <div class="sl-when">Sends {whenLabel(scheduled.item.send_at, clock.today)}</div>
        <div class="sl-subject">{scheduled.item.subject || '(no subject)'}</div>
      </div>
    </div>
    <p class="sl-note" class:warn={!scheduled.item.on_server}>{note}</p>
    <div class="sl-actions">
      <button type="button" class="sl-btn primary" disabled={scheduled.cancelling} onclick={() => { onsendnow?.(); onclose(); }}>
        <Icon name="send" size={12} /> Send now
      </button>
      <button type="button" class="sl-btn" disabled={scheduled.cancelling} onclick={() => { onedit?.(); onclose(); }}>
        <Icon name="pencil" size={12} /> Edit
      </button>
    </div>
    <div class="sl-sep"></div>
    <div class="sl-heading">Change the time</div>
  {:else}
    <div class="sl-heading">Send later</div>
  {/if}

  {#each choices as c (c.label)}
    <button type="button" class="sl-choice" onclick={() => pick(c.at)}>
      <span>{c.label}</span>
      <span class="sl-choice-time">{short(c.at)}</span>
    </button>
  {/each}

  <div class="sl-sep"></div>
  <div class="sl-heading">Pick a date and time</div>
  <div class="sl-custom" class:up={above}>
    <DateField label="Send on" value={day} onchange={(v) => (day = v)} />
    <input
      class="sl-time"
      class:invalid={minutes === null}
      type="text"
      aria-label="Send at"
      title="Any time, e.g. 8:07 AM or 20:07 (↑ / ↓ change it by a minute)"
      spellcheck="false"
      autocomplete="off"
      bind:value={timeText}
      onkeydown={onTimeKeydown}
      onblur={() => { if (minutes !== null) timeText = clockText(minutes); }}
    />
  </div>
  <button
    type="button"
    class="sl-btn primary sl-schedule"
    disabled={!custom || customPast}
    title={!custom ? 'Type a time, e.g. 8:07 AM' : customPast ? 'Pick a time that hasn’t passed' : undefined}
    onclick={() => custom && pick(custom)}
  >
    <Icon name="clock" size={12} /> {scheduled ? 'Change time' : 'Schedule'}
  </button>

  {#if !scheduled}
    <p class="sl-note" class:warn={!outlook}>{note}</p>
  {/if}
</div>

<style>
  .send-later {
    position: fixed;
    z-index: 600;
    display: flex;
    flex-direction: column;
    padding: 6px;
    border: 1px solid var(--border-muted);
    border-radius: 8px;
    background: var(--bg-overlay);
    box-shadow: var(--shadow-md), 0 10px 28px rgba(0, 0, 0, 0.35);
    font-size: var(--text-sm);
    color: var(--text-primary);
  }

  .sl-heading {
    padding: 6px 8px 4px;
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    color: var(--text-tertiary);
  }

  .sl-choice {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    padding: 6px 8px;
    border: none;
    border-radius: 5px;
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .sl-choice:hover { background: var(--accent-dim); }

  .sl-choice-time {
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    white-space: nowrap;
  }

  .sl-sep {
    height: 1px;
    margin: 5px 2px;
    background: var(--border-subtle);
  }

  .sl-custom {
    display: flex;
    gap: 6px;
    padding: 2px 8px 6px;
  }

  /* Near the bottom of the window, the month opens upwards. */
  .sl-custom.up :global(.date-pop) {
    top: auto;
    bottom: calc(100% + 4px);
  }

  .sl-time {
    width: 96px;
    height: 30px;
    padding: 0 8px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: calc(13px * var(--text-scale));
    font-variant-numeric: tabular-nums;
  }

  .sl-time:focus {
    outline: none;
    border-color: var(--accent);
  }

  .sl-time.invalid { border-color: var(--color-error); }

  .sl-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    height: 28px;
    padding: 0 12px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    cursor: pointer;
  }

  .sl-btn.primary {
    border-color: var(--accent);
    background: var(--accent);
    color: var(--on-accent);
  }

  .sl-btn:disabled { opacity: 0.5; cursor: default; }

  .sl-schedule { margin: 0 8px 4px; }

  .sl-note {
    margin: 6px 8px 4px;
    font-size: var(--text-xs);
    line-height: 1.45;
    color: var(--text-secondary);
  }

  .sl-note.warn { color: var(--color-warning); }

  .sl-current {
    display: flex;
    gap: 8px;
    padding: 6px 8px 0;
    color: var(--accent);
  }

  .sl-current > :global(svg) { margin-top: 2px; }

  .sl-when { font-weight: var(--weight-semibold); color: var(--text-primary); }

  .sl-subject {
    max-width: 240px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-xs);
    color: var(--text-secondary);
  }

  .sl-actions {
    display: flex;
    gap: 6px;
    padding: 0 8px 4px;
  }
</style>

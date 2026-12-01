<script lang="ts">
  // Month: whole weeks, events in lanes (bars for all-day and multi-day
  // events, a dot and time for the rest), "+N more" when a day is full.
  import { calendarStore } from '$lib/stores/calendar.svelte';
  import { clock } from '$lib/stores/clock.svelte';
  import { dayKey, eventEnd, eventStart, formatTime, sameDay, spansDays } from '$lib/calendar/dates';
  import { layoutSpans, type SpanBar } from '$lib/calendar/layout';
  import { eventClasses, eventTitle } from '$lib/calendar/eventStyle';
  import { eventEditor } from '$lib/stores/eventEditor.svelte';
  import { addDays } from '$lib/calendar/dates';
  import type { CalendarEvent } from '$lib/api';

  /** Height of one event line, and of a day's date line, px. */
  const LINE = 21;
  const DATE_LINE = 26;

  const days = $derived(calendarStore.days);
  const month = $derived(calendarStore.anchor.getMonth());
  const weeks = $derived(
    Array.from({ length: days.length / 7 }, (_, w) => days.slice(w * 7, w * 7 + 7)),
  );
  const weekdays = $derived(days.slice(0, 7).map(d => ({
    short: d.toLocaleDateString([], { weekday: 'short' }),
    long:  d.toLocaleDateString([], { weekday: 'long' }),
  })));

  let gridHeight = $state(0);
  /** Event lines that fit in a day. */
  const maxLines = $derived(
    Math.max(1, Math.floor(((gridHeight || 600) / Math.max(1, weeks.length) - DATE_LINE - 4) / LINE)),
  );

  interface WeekLayout {
    days:   Date[];
    bars:   SpanBar[];
    /** Per day: events left out ("+N more"). */
    hidden: number[];
  }

  const layouts = $derived<WeekLayout[]>(
    weeks.map(week => {
      const all = layoutSpans(calendarStore.visibleEvents, week, true);
      const overflow = all.some(b => b.lane >= maxLines);
      const lanes = overflow ? maxLines - 1 : maxLines;
      const hidden = week.map((_, i) => all.filter(b => b.lane >= lanes && b.from <= i && b.to >= i).length);
      return { days: week, bars: all.filter(b => b.lane < lanes), hidden };
    }),
  );

  function open(e: MouseEvent, event: CalendarEvent) {
    e.stopPropagation();
    if (suppressClick) return;
    calendarStore.openPeek(event, e.currentTarget as Element);
  }

  // ── Dragging an event to another day ────────────────────────────────────
  const THRESHOLD = 4;
  let weeksEl = $state<HTMLDivElement | null>(null);
  let drag = $state<{ event: CalendarEvent; x0: number; y0: number; index0: number; days: number; active: boolean } | null>(null);
  let suppressClick = false;

  /** Index into `days` of the cell under the pointer. */
  function dayIndex(e: PointerEvent): number {
    const rect = weeksEl!.getBoundingClientRect();
    const col = Math.min(6, Math.max(0, Math.floor(((e.clientX - rect.left) / rect.width) * 7)));
    const row = Math.min(weeks.length - 1, Math.max(0, Math.floor(((e.clientY - rect.top) / rect.height) * weeks.length)));
    return row * 7 + col;
  }

  function press(e: PointerEvent, event: CalendarEvent) {
    if (e.button !== 0 || !weeksEl || !eventEditor.canMove(event)) return;
    e.stopPropagation();
    drag = { event, x0: e.clientX, y0: e.clientY, index0: dayIndex(e), days: 0, active: false };
  }

  function onPointerMove(e: PointerEvent) {
    if (!drag) return;
    if (!drag.active && Math.hypot(e.clientX - drag.x0, e.clientY - drag.y0) < THRESHOLD) return;
    drag.active = true;
    calendarStore.closePeek();
    drag.days = dayIndex(e) - drag.index0;
  }

  function onPointerUp() {
    const d = drag;
    drag = null;
    if (!d?.active) return;
    suppressClick = true;
    setTimeout(() => (suppressClick = false), 0);
    eventEditor.moveByDays(d.event, d.days);
  }

  /** Days the dragged event would cover (outlined while dragging). */
  const dropKeys = $derived.by(() => {
    if (!drag?.active) return new Set<string>();
    const start = addDays(eventStart(drag.event), drag.days);
    const end = addDays(eventEnd(drag.event), drag.days);
    const last = end.getTime() > start.getTime() ? new Date(end.getTime() - 1) : start;
    const keys = new Set<string>();
    for (let d = new Date(start.getFullYear(), start.getMonth(), start.getDate()); d <= last; d = addDays(d, 1)) keys.add(dayKey(d));
    return keys;
  });

  const isPeeked = (event: CalendarEvent) => calendarStore.peek?.event.id === event.id;
  const dayLabel = (d: Date) => d.toLocaleDateString([], { weekday: 'long', month: 'long', day: 'numeric' });
</script>

<svelte:window onpointermove={onPointerMove} onpointerup={onPointerUp} onpointercancel={() => (drag = null)} />

<div class="month" class:dragging={drag?.active}>
  <div class="weekdays">
    {#each weekdays as w (w.long)}
      <span title={w.long}>{w.short}</span>
    {/each}
  </div>

  <div class="weeks" style:--weeks={weeks.length} bind:clientHeight={gridHeight} bind:this={weeksEl}>
    {#each layouts as week (dayKey(week.days[0]))}
      <div class="week" style:--line="{LINE}px" style:--date-line="{DATE_LINE}px">
        {#each week.days as d, i (dayKey(d))}
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
          <div
            class="day"
            class:other={d.getMonth() !== month}
            class:today={sameDay(d, clock.today)}
            class:drop={dropKeys.has(dayKey(d))}
            style:grid-column={i + 1}
            onclick={(e) => !suppressClick && eventEditor.openQuick(d, addDays(d, 1), true, e.clientX, e.clientY)}
          >
            <button class="date" title="Show {dayLabel(d)}" onclick={(e) => { e.stopPropagation(); calendarStore.goTo(d, 'day'); }}>
              {d.getDate() === 1 ? `${d.toLocaleDateString([], { month: 'short' })} 1` : d.getDate()}
            </button>
            {#if week.hidden[i] > 0}
              <button
                class="more"
                style:top="calc(var(--date-line) + {maxLines - 1} * var(--line))"
                onclick={(e) => { e.stopPropagation(); calendarStore.goTo(d, 'day'); }}
              >+{week.hidden[i]} more</button>
            {/if}
          </div>
        {/each}

        {#each week.bars as bar (bar.event.id)}
          {@const filled = spansDays(bar.event)}
          <button
            class="ev {eventClasses(bar.event)}"
            class:bar={filled}
            class:dot-item={!filled}
            class:peeked={isPeeked(bar.event)}
            class:cont-before={bar.continuesBefore}
            class:cont-after={bar.continuesAfter}
            style:--ev={calendarStore.colorOf(bar.event)}
            style:left="calc({bar.from} / 7 * 100% + 3px)"
            style:width="calc({bar.to - bar.from + 1} / 7 * 100% - 7px)"
            style:top="calc(var(--date-line) + {bar.lane} * var(--line))"
            title={eventTitle(bar.event)}
            onclick={(e) => open(e, bar.event)}
            ondblclick={() => eventEditor.canEdit(bar.event) && eventEditor.requestEdit(bar.event)}
            onpointerdown={(e) => press(e, bar.event)}
            class:lifted={drag?.active && drag.event.id === bar.event.id}
          >
            {#if !filled}
              <span class="dot"></span>
              <span class="time">{formatTime(eventStart(bar.event))}</span>
            {/if}
            <span class="title">{eventTitle(bar.event)}</span>
          </button>
        {/each}
      </div>
    {/each}
  </div>
</div>

<style>
  .month {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  .weekdays {
    display: grid;
    grid-template-columns: repeat(7, minmax(0, 1fr));
    border-bottom: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }

  .weekdays span {
    padding: 8px 10px 6px;
    font-size: calc(12px * var(--text-scale));
    color: var(--text-secondary);
  }

  .weeks {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-rows: repeat(var(--weeks), minmax(0, 1fr));
  }

  .week {
    position: relative;
    display: grid;
    grid-template-columns: repeat(7, minmax(0, 1fr));
    border-bottom: 1px solid var(--border-subtle);
    min-height: 0;
    overflow: hidden;
  }

  .day {
    grid-row: 1;
    position: relative;
    border-left: 1px solid var(--border-subtle);
    min-width: 0;
  }

  .day:first-child {
    border-left: none;
  }

  .day.other {
    background: color-mix(in srgb, var(--bg-inset) 50%, var(--bg-base));
  }

  .month.dragging {
    cursor: grabbing;
    user-select: none;
  }

  .day.drop {
    background: var(--accent-dim);
    box-shadow: inset 0 0 0 2px var(--accent-border);
  }

  .ev.lifted {
    opacity: 0.4;
  }

  .date {
    margin: 4px 0 0 6px;
    height: 20px;
    min-width: 20px;
    padding: 0 5px;
    border: none;
    border-radius: 10px;
    background: transparent;
    font: inherit;
    font-size: calc(12px * var(--text-scale));
    color: var(--text-primary);
    cursor: pointer;
  }

  .day.other .date {
    color: var(--text-tertiary);
  }

  .date:hover {
    background: var(--bg-overlay);
  }

  .day.today .date {
    background: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
  }

  .more {
    position: absolute;
    left: 3px;
    right: 3px;
    height: calc(var(--line) - 2px);
    padding: 0 6px;
    border: none;
    border-radius: 4px;
    background: transparent;
    font: inherit;
    font-size: calc(11.5px * var(--text-scale));
    font-weight: 500;
    color: var(--text-secondary);
    text-align: left;
    cursor: pointer;
  }

  .more:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .ev {
    position: absolute;
    height: calc(var(--line) - 2px);
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 0 6px;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--text-primary);
    font: inherit;
    font-size: calc(11.5px * var(--text-scale));
    text-align: left;
    white-space: nowrap;
    overflow: hidden;
    cursor: pointer;
  }

  .ev:hover {
    background: var(--bg-overlay);
  }

  .ev.bar {
    background: color-mix(in srgb, var(--ev) 22%, var(--bg-base));
    border-left: 3px solid var(--ev);
  }

  .ev.bar:hover {
    background: color-mix(in srgb, var(--ev) 32%, var(--bg-base));
  }

  .ev.peeked {
    box-shadow: 0 0 0 1px var(--ev);
    background: color-mix(in srgb, var(--ev) 28%, var(--bg-base));
  }

  .ev.cont-before {
    border-top-left-radius: 0;
    border-bottom-left-radius: 0;
  }

  .ev.cont-after {
    border-top-right-radius: 0;
    border-bottom-right-radius: 0;
  }

  .dot {
    width: 8px;
    height: 8px;
    flex-shrink: 0;
    border-radius: 50%;
    background: var(--ev);
  }

  .ev.tentative .dot,
  .ev.unanswered .dot,
  .ev.free .dot {
    background: transparent;
    box-shadow: inset 0 0 0 1.5px var(--ev);
  }

  .time {
    color: var(--text-secondary);
    flex-shrink: 0;
  }

  .title {
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .ev.cancelled .title,
  .ev.declined .title {
    text-decoration: line-through;
    color: var(--text-tertiary);
  }
</style>

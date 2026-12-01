<script lang="ts">
  // Day, Work week and Week: an all-day strip over a 24-hour grid, one
  // column per day.
  import { onMount, untrack } from 'svelte';
  import { calendarStore } from '$lib/stores/calendar.svelte';
  import { clock } from '$lib/stores/clock.svelte';
  import { dayKey, eventEnd, eventStart, formatHour, formatTime, isWorkday, sameDay } from '$lib/calendar/dates';
  import { laneCount, layoutDay, layoutSpans } from '$lib/calendar/layout';
  import { eventClasses, eventTitle } from '$lib/calendar/eventStyle';
  import { eventEditor } from '$lib/stores/eventEditor.svelte';
  import { addDays } from '$lib/calendar/dates';
  import type { CalendarEvent } from '$lib/api';

  /** Height of one hour, px. */
  const HOUR = 48;
  const LANE = 22;
  /** All-day lanes shown before the strip scrolls. */
  const MAX_LANES = 4;
  const WORK_START = 8;
  const WORK_END = 17;
  /** Scrolled to on opening. */
  const FIRST_HOUR = 7.5;

  const days = $derived(calendarStore.days);
  const events = $derived(calendarStore.visibleEvents);
  const columns = $derived(days.map(day => ({ day, blocks: layoutDay(events, day) })));
  const bars = $derived(layoutSpans(events, days));
  const lanes = $derived(laneCount(bars));
  const hours = Array.from({ length: 24 }, (_, h) => h);

  let scroller = $state<HTMLDivElement | null>(null);
  /** Width of the grid's scrollbar, so the header lines up. */
  let scrollbar = $state(0);
  let now = $state(new Date());

  onMount(() => {
    const timer = setInterval(() => (now = new Date()), 60_000);
    return () => clearInterval(timer);
  });

  // Scroll to the working day when the view opens or changes its kind.
  $effect(() => {
    void calendarStore.view;
    untrack(() => {
      if (!scroller) return;
      scroller.scrollTop = FIRST_HOUR * HOUR;
    });
  });

  $effect(() => {
    if (!scroller) return;
    const el = scroller;
    const measure = () => (scrollbar = el.offsetWidth - el.clientWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  });

  const nowTop = $derived((now.getHours() * 60 + now.getMinutes()) / 60 * HOUR);

  function open(e: MouseEvent, event: CalendarEvent) {
    e.stopPropagation();
    if (suppressClick) return;
    calendarStore.openPeek(event, e.currentTarget as Element);
  }

  // ── Dragging: move or resize an event, or drag out a new one ───────────────
  /** Gutter width (px), as in the CSS. */
  const GUTTER = 56;
  const SNAP = 15;
  /** Pointer travel (px) before a press becomes a drag. */
  const THRESHOLD = 4;

  interface Drag {
    kind:   'move' | 'resize' | 'create';
    event?: CalendarEvent;
    x0:     number;
    y0:     number;
    /** Day and minutes where the press was. */
    day0:   number;
    min0:   number;
    active: boolean;
    /** The dragged event's new times / the new event's range. */
    start:  Date;
    end:    Date;
  }

  let body = $state<HTMLDivElement | null>(null);
  let drag = $state<Drag | null>(null);
  /** A drag just ended: the click that follows isn't a click. */
  let suppressClick = false;

  const snap = (minutes: number) => Math.round(minutes / SNAP) * SNAP;

  /** Day index and minutes since midnight under the pointer. */
  function at(e: PointerEvent): { day: number; minutes: number } {
    const rect = body!.getBoundingClientRect();
    const width = (rect.width - GUTTER) / days.length;
    const day = Math.min(days.length - 1, Math.max(0, Math.floor((e.clientX - rect.left - GUTTER) / width)));
    const minutes = Math.min(24 * 60, Math.max(0, ((e.clientY - rect.top) / HOUR) * 60));
    return { day, minutes };
  }

  const atMinutes = (day: number, minutes: number) => {
    const d = days[day];
    return new Date(d.getFullYear(), d.getMonth(), d.getDate(), 0, minutes);
  };

  function pressEvent(e: PointerEvent, event: CalendarEvent) {
    if (e.button !== 0 || !body || !eventEditor.canMove(event)) return;
    e.stopPropagation();
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const where = at(e);
    drag = {
      kind: rect.bottom - e.clientY < 7 ? 'resize' : 'move',
      event, x0: e.clientX, y0: e.clientY, day0: where.day, min0: where.minutes, active: false,
      start: eventStart(event), end: eventEnd(event),
    };
  }

  function pressSlot(e: PointerEvent) {
    if (e.button !== 0 || !body || eventEditor.writable().length === 0) return;
    const where = at(e);
    const start = atMinutes(where.day, Math.floor(where.minutes / 30) * 30);
    drag = {
      kind: 'create', x0: e.clientX, y0: e.clientY, day0: where.day, min0: where.minutes, active: false,
      start, end: new Date(start.getTime() + 30 * 60_000),
    };
  }

  // All-day bars move by whole days.
  let strip = $state<HTMLDivElement | null>(null);
  let barDrag = $state<{ event: CalendarEvent; x0: number; day0: number; days: number; active: boolean } | null>(null);

  function stripDay(clientX: number): number {
    const rect = strip!.getBoundingClientRect();
    return Math.min(days.length - 1, Math.max(0, Math.floor(((clientX - rect.left) / rect.width) * days.length)));
  }

  function pressBar(e: PointerEvent, event: CalendarEvent) {
    if (e.button !== 0 || !strip || !eventEditor.canMove(event)) return;
    e.stopPropagation();
    barDrag = { event, x0: e.clientX, day0: stripDay(e.clientX), days: 0, active: false };
  }

  function onPointerMove(e: PointerEvent) {
    if (barDrag) {
      if (!barDrag.active && Math.abs(e.clientX - barDrag.x0) < THRESHOLD) return;
      barDrag.active = true;
      calendarStore.closePeek();
      barDrag.days = stripDay(e.clientX) - barDrag.day0;
      return;
    }
    if (!drag) return;
    if (!drag.active && Math.hypot(e.clientX - drag.x0, e.clientY - drag.y0) < THRESHOLD) return;
    drag.active = true;
    calendarStore.closePeek();
    const where = at(e);
    if (drag.kind === 'create') {
      const a = Math.floor(drag.min0 / SNAP) * SNAP;
      const b = snap(where.minutes);
      drag.start = atMinutes(drag.day0, Math.min(a, b));
      drag.end = atMinutes(drag.day0, Math.max(a, b, Math.min(a, b) + SNAP));
      return;
    }
    const event = drag.event!;
    const moved = snap(where.minutes - drag.min0);
    if (drag.kind === 'resize') {
      const start = eventStart(event);
      const end = new Date(eventEnd(event).getTime() + moved * 60_000);
      drag.end = new Date(Math.max(end.getTime(), start.getTime() + SNAP * 60_000));
    } else {
      const shift = moved * 60_000;
      const dayShift = where.day - drag.day0;
      drag.start = addDays(new Date(eventStart(event).getTime() + shift), dayShift);
      drag.end = addDays(new Date(eventEnd(event).getTime() + shift), dayShift);
    }
  }

  function onPointerUp() {
    const b = barDrag;
    barDrag = null;
    if (b?.active) {
      suppressClick = true;
      setTimeout(() => (suppressClick = false), 0);
      eventEditor.moveByDays(b.event, b.days);
      return;
    }
    const d = drag;
    drag = null;
    if (!d?.active) return;
    suppressClick = true;
    setTimeout(() => (suppressClick = false), 0);
    if (d.kind === 'create') {
      const rect = body!.getBoundingClientRect();
      const width = (rect.width - GUTTER) / days.length;
      const x = rect.left + GUTTER + (d.day0 + 1) * width;
      const y = rect.top + ((d.start.getHours() * 60 + d.start.getMinutes()) / 60) * HOUR;
      eventEditor.openQuick(d.start, d.end, false, x, y);
    } else if (d.start.getTime() !== eventStart(d.event!).getTime() || d.end.getTime() !== eventEnd(d.event!).getTime()) {
      eventEditor.moveEvent(d.event!, d.start, d.end);
    }
  }

  /** The drag's outline in a column, in minutes (clipped to that day). */
  function ghostIn(day: Date): { top: number; bottom: number } | null {
    if (!drag?.active) return null;
    const from = day.getTime();
    const to = addDays(day, 1).getTime();
    const start = Math.max(drag.start.getTime(), from);
    const end = Math.min(drag.end.getTime(), to);
    if (end <= start && !(drag.start.getTime() >= from && drag.start.getTime() < to)) return null;
    return { top: (start - from) / 60_000, bottom: Math.max((end - from) / 60_000, (start - from) / 60_000 + SNAP) };
  }

  const isPeeked = (event: CalendarEvent) => calendarStore.peek?.event.id === event.id;

  function edit(event: CalendarEvent) {
    if (eventEditor.canEdit(event)) eventEditor.requestEdit(event);
  }

  /** Click on free time: a new half-hour event there. */
  function slotClick(e: MouseEvent, day: Date) {
    if (suppressClick) return;
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const minutes = Math.floor(((e.clientY - rect.top) / HOUR) * 2) * 30;
    const start = new Date(day.getFullYear(), day.getMonth(), day.getDate(), 0, minutes);
    eventEditor.openQuick(start, new Date(start.getTime() + 30 * 60_000), false, e.clientX, e.clientY);
  }

  /** Click on the all-day strip: a new all-day event that day. */
  function allDayClick(e: MouseEvent) {
    if (suppressClick) return;
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const i = Math.min(days.length - 1, Math.max(0, Math.floor(((e.clientX - rect.left) / rect.width) * days.length)));
    eventEditor.openQuick(days[i], addDays(days[i], 1), true, e.clientX, e.clientY);
  }

  function timeRange(event: CalendarEvent): string {
    return `${formatTime(eventStart(event))} – ${formatTime(eventEnd(event))}`;
  }
</script>

<svelte:window onpointermove={onPointerMove} onpointerup={onPointerUp} onpointercancel={() => { drag = null; barDrag = null; }} />

<div class="tg" class:dragging={drag?.active || barDrag?.active} style:--cols={days.length} style:--hour="{HOUR}px" style:--scrollbar="{scrollbar}px">
  <!-- Day names -->
  <div class="tg-row tg-head">
    <div class="gutter"></div>
    {#each days as d (dayKey(d))}
      <button
        class="day-head"
        class:today={sameDay(d, clock.today)}
        title="Show {d.toLocaleDateString([], { weekday: 'long', month: 'long', day: 'numeric' })}"
        onclick={() => calendarStore.goTo(d, 'day')}
      >
        <span class="dow">{d.toLocaleDateString([], { weekday: 'short' })}</span>
        <span class="dnum">{d.getDate()}</span>
      </button>
    {/each}
  </div>

  <!-- All-day and multi-day events -->
  <div class="tg-row tg-allday" style:--lanes={Math.max(1, Math.min(lanes, MAX_LANES))}>
    <div class="gutter allday-label">{lanes > 0 ? 'All day' : ''}</div>
    <div class="allday-area" style:--lane="{LANE}px">
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
      <div class="allday-lanes" style:height="{Math.max(1, lanes) * LANE + 4}px" onclick={allDayClick} bind:this={strip}>
        {#each bars as bar (bar.event.id)}
          <button
            class="ev bar {eventClasses(bar.event)}"
            class:peeked={isPeeked(bar.event)}
            class:cont-before={bar.continuesBefore}
            class:cont-after={bar.continuesAfter}
            class:lifted={barDrag?.active && barDrag.event.id === bar.event.id}
            style:--ev={calendarStore.colorOf(bar.event)}
            style:left="calc({bar.from} / var(--cols) * 100% + 2px)"
            style:width="calc({bar.to - bar.from + 1} / var(--cols) * 100% - 5px)"
            style:top="{bar.lane * LANE + 2}px"
            onclick={(e) => open(e, bar.event)}
            ondblclick={() => edit(bar.event)}
            onpointerdown={(e) => pressBar(e, bar.event)}
          >
            <span class="ev-title">{eventTitle(bar.event)}</span>
            {#if !bar.event.all_day}<span class="ev-meta">{formatTime(eventStart(bar.event))}</span>{/if}
          </button>
        {/each}
        {#if barDrag?.active}
          {@const moving = bars.find(x => x.event.id === barDrag?.event.id)}
          {#if moving}
            {@const from = Math.max(0, moving.from + barDrag.days)}
            {@const to = Math.min(days.length - 1, moving.to + barDrag.days)}
            {#if to >= from}
              <div
                class="ghost bar-ghost"
                style:--ev={calendarStore.colorOf(moving.event)}
                style:left="calc({from} / var(--cols) * 100% + 2px)"
                style:width="calc({to - from + 1} / var(--cols) * 100% - 5px)"
                style:top="{moving.lane * LANE + 2}px"
              >{eventTitle(moving.event)}</div>
            {/if}
          {/if}
        {/if}
      </div>
    </div>
  </div>

  <!-- The hours -->
  <div class="tg-scroll" bind:this={scroller}>
    <div class="tg-body" style:height="{24 * HOUR}px" bind:this={body}>
      <div class="gutter hours">
        {#each hours as h (h)}
          {#if h > 0}<span class="hour-label" style:top="{h * HOUR}px">{formatHour(h)}</span>{/if}
        {/each}
      </div>
      {#each columns as { day, blocks } (dayKey(day))}
        {@const ghost = ghostIn(day)}
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <div class="day-col" class:today={sameDay(day, clock.today)} onclick={(e) => slotClick(e, day)} onpointerdown={pressSlot}>
          {#if isWorkday(day)}
            <div class="work-hours" style:top="{WORK_START * HOUR}px" style:height="{(WORK_END - WORK_START) * HOUR}px"></div>
          {/if}
          {#each blocks as b (b.event.id)}
            {@const minutes = b.bottom - b.top}
            <button
              class="ev block {eventClasses(b.event)}"
              class:peeked={isPeeked(b.event)}
              class:lifted={drag?.active && drag.event?.id === b.event.id}
              class:movable={eventEditor.canMove(b.event)}
              class:short={minutes < 45}
              class:cont-before={b.continuesBefore}
              class:cont-after={b.continuesAfter}
              style:--ev={calendarStore.colorOf(b.event)}
              style:top="{(b.top / 60) * HOUR}px"
              style:height="{(minutes / 60) * HOUR - 2}px"
              style:left="calc({b.left * 100}% + 2px)"
              style:width="calc({b.width * 100}% - 5px)"
              title="{eventTitle(b.event)}&#10;{timeRange(b.event)}{b.event.location ? `\n${b.event.location}` : ''}"
              onclick={(e) => open(e, b.event)}
              ondblclick={() => edit(b.event)}
              onpointerdown={(e) => pressEvent(e, b.event)}
            >
              <span class="ev-title">{eventTitle(b.event)}</span>
              {#if minutes < 45}
                {#if b.event.location}<span class="ev-meta">{b.event.location}</span>{/if}
              {:else}
                <span class="ev-meta">{timeRange(b.event)}</span>
                {#if b.event.location && minutes >= 75}<span class="ev-meta">{b.event.location}</span>{/if}
              {/if}
            </button>
          {/each}
          {#if sameDay(day, now)}
            <div class="now-line" style:top="{nowTop}px" aria-hidden="true"></div>
          {/if}
          {#if ghost && drag}
            <div
              class="ghost"
              style:--ev={drag.event ? calendarStore.colorOf(drag.event) : 'var(--accent)'}
              style:top="{(ghost.top / 60) * HOUR}px"
              style:height="{((ghost.bottom - ghost.top) / 60) * HOUR - 2}px"
            >
              <span>{drag.event ? eventTitle(drag.event) : 'New event'}</span>
              <span class="ghost-time">{formatTime(drag.start)} – {formatTime(drag.end)}</span>
            </div>
          {/if}
        </div>
      {/each}
    </div>
  </div>
</div>

<style>
  .tg {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    --gutter: 56px;
  }

  .tg-row {
    display: grid;
    grid-template-columns: var(--gutter) repeat(var(--cols), minmax(0, 1fr));
    padding-right: var(--scrollbar);
    flex-shrink: 0;
  }

  .gutter {
    position: relative;
  }

  .tg-head {
    border-bottom: 1px solid var(--border-subtle);
  }

  .day-head {
    display: flex;
    align-items: baseline;
    gap: 6px;
    padding: 8px 8px 6px;
    border: none;
    border-left: 1px solid var(--border-subtle);
    background: transparent;
    font: inherit;
    color: var(--text-secondary);
    cursor: pointer;
    text-align: left;
    min-width: 0;
  }

  .day-head:hover .dnum {
    color: var(--accent);
  }

  .dow {
    font-size: calc(12px * var(--text-scale));
  }

  .dnum {
    font-size: calc(18px * var(--text-scale));
    font-weight: 500;
    color: var(--text-primary);
  }

  .day-head.today .dow {
    color: var(--accent);
    font-weight: 600;
  }

  .day-head.today .dnum {
    color: var(--accent);
    font-weight: 700;
  }

  /* All-day strip */
  .tg-allday {
    grid-template-columns: var(--gutter) minmax(0, 1fr);
    border-bottom: 1px solid var(--border-muted);
  }

  .allday-label {
    font-size: calc(10.5px * var(--text-scale));
    color: var(--text-tertiary);
    text-align: right;
    padding: 6px 8px 0 0;
  }

  .allday-area {
    max-height: calc(var(--lanes) * var(--lane) + 4px);
    overflow-y: auto;
    background-image: repeating-linear-gradient(
      to right,
      var(--border-subtle) 0 1px,
      transparent 1px calc(100% / var(--cols))
    );
  }

  .allday-lanes {
    position: relative;
    min-height: calc(var(--lane) + 4px);
  }

  /* Hours */
  .tg-scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overflow-x: hidden;
  }

  .tg-body {
    position: relative;
    display: grid;
    grid-template-columns: var(--gutter) repeat(var(--cols), minmax(0, 1fr));
  }

  .hour-label {
    position: absolute;
    right: 8px;
    transform: translateY(-50%);
    font-size: calc(10.5px * var(--text-scale));
    color: var(--text-tertiary);
    white-space: nowrap;
  }

  .day-col {
    position: relative;
    border-left: 1px solid var(--border-subtle);
    /* Outside working hours: a shade darker than the working day. */
    background-color: color-mix(in srgb, var(--bg-inset) 80%, var(--bg-base));
    background-image:
      repeating-linear-gradient(to bottom, var(--border-subtle) 0 1px, transparent 1px var(--hour)),
      repeating-linear-gradient(to bottom, transparent 0 calc(var(--hour) / 2), color-mix(in srgb, var(--border-subtle) 50%, transparent) calc(var(--hour) / 2) calc(var(--hour) / 2 + 1px), transparent calc(var(--hour) / 2 + 1px) var(--hour));
  }

  .work-hours {
    position: absolute;
    left: 0;
    right: 0;
    background: color-mix(in srgb, var(--bg-surface) 60%, var(--bg-base));
    z-index: 0;
    /* The hour lines repeat every hour, so they line up from 8:00. */
    background-image: inherit;
  }

  .now-line {
    position: absolute;
    left: -1px;
    right: 0;
    height: 2px;
    background: var(--color-error);
    z-index: 3;
    pointer-events: none;
  }

  .now-line::before {
    content: '';
    position: absolute;
    left: -4px;
    top: -3px;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--color-error);
  }

  /* Dragging */
  .tg.dragging {
    cursor: grabbing;
    user-select: none;
  }

  .ev.block.movable::after {
    content: '';
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 6px;
    cursor: ns-resize;
  }

  .ev.lifted {
    opacity: 0.35;
  }

  .ghost {
    position: absolute;
    left: 2px;
    right: 3px;
    z-index: 4;
    display: flex;
    flex-direction: column;
    gap: 1px;
    padding: 2px 6px 2px 7px;
    border-left: 3px solid var(--ev);
    border-radius: 4px;
    background: color-mix(in srgb, var(--ev) 45%, var(--bg-base));
    box-shadow: var(--shadow-md);
    font-size: calc(12px * var(--text-scale));
    font-weight: 600;
    color: var(--text-primary);
    pointer-events: none;
    overflow: hidden;
  }

  .bar-ghost {
    height: calc(var(--lane) - 3px);
    right: auto;
    justify-content: center;
    padding-top: 0;
    padding-bottom: 0;
    white-space: nowrap;
  }

  .ghost-time {
    font-size: calc(11px * var(--text-scale));
    font-weight: 400;
    color: var(--text-secondary);
  }

  /* Events */
  .ev {
    position: absolute;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 1px;
    overflow: hidden;
    padding: 2px 6px 2px 7px;
    border: none;
    border-left: 3px solid var(--ev);
    border-radius: 4px;
    background: color-mix(in srgb, var(--ev) 20%, var(--bg-base));
    color: var(--text-primary);
    font: inherit;
    text-align: left;
    cursor: pointer;
    z-index: 1;
  }

  .ev:hover {
    background: color-mix(in srgb, var(--ev) 30%, var(--bg-base));
    z-index: 2;
  }

  .ev.peeked {
    background: color-mix(in srgb, var(--ev) 42%, var(--bg-base));
    box-shadow: 0 0 0 1px var(--ev), var(--shadow-sm);
    z-index: 2;
  }

  .ev.block {
    box-shadow: 0 0 0 1px var(--bg-base);
  }

  .ev.bar {
    height: calc(var(--lane) - 3px);
    flex-direction: row;
    align-items: center;
    gap: 6px;
    padding-top: 0;
    padding-bottom: 0;
  }

  .ev.short {
    flex-direction: row;
    align-items: baseline;
    gap: 6px;
    padding-top: 1px;
  }

  .ev.cont-before {
    border-top-left-radius: 0;
    border-bottom-left-radius: 0;
  }

  .ev.cont-after {
    border-top-right-radius: 0;
    border-bottom-right-radius: 0;
  }

  .ev-title {
    font-size: calc(12px * var(--text-scale));
    font-weight: 600;
    line-height: calc(15px * var(--text-scale));
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 100%;
    flex-shrink: 0;
  }

  .block:not(.short) .ev-title {
    white-space: normal;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
  }

  .ev-meta {
    font-size: calc(11px * var(--text-scale));
    line-height: calc(14px * var(--text-scale));
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 100%;
    min-width: 0;
  }

  /* Free and tentative time, unanswered invitations, cancelled and declined events */
  .ev.free {
    background: var(--bg-base);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--ev) 55%, transparent);
  }

  .ev.tentative,
  .ev.unanswered {
    background-image: repeating-linear-gradient(
      135deg,
      transparent 0 5px,
      color-mix(in srgb, var(--ev) 22%, transparent) 5px 9px
    );
  }

  .ev.unanswered {
    background-color: var(--bg-base);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--ev) 55%, transparent);
  }

  .ev.away {
    border-left-color: color-mix(in srgb, var(--ev) 50%, #8b5fc9);
  }

  .ev.cancelled .ev-title,
  .ev.declined .ev-title {
    text-decoration: line-through;
    color: var(--text-tertiary);
  }

  .ev.cancelled,
  .ev.declined {
    background: color-mix(in srgb, var(--ev) 8%, var(--bg-base));
  }
</style>

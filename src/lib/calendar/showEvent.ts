// Open an event found by a search: its day in the calendar, with its details.

import { tick } from 'svelte';
import type { CalendarEvent } from '$lib/api';
import { switchMode } from '$lib/appMode';
import { calendarStore } from '$lib/stores/calendar.svelte';
import { matchesFilter } from '$lib/calendar/filter';

/** All-day events are dates (no zone); others are instants. */
export function eventStartDate(e: CalendarEvent): Date {
  return e.all_day ? new Date(`${e.start.slice(0, 10)}T00:00:00`) : new Date(e.start);
}

/** Show it in the calendar, on its day, with its details open. */
export async function showEvent(e: CalendarEvent) {
  switchMode('calendar');
  // The calendar's filter would hide it: show everything again.
  if (!matchesFilter(e, calendarStore.filter)) calendarStore.clearFilter();
  calendarStore.goTo(eventStartDate(e), 'day');
  // Once the day has loaded and drawn its events.
  for (let i = 0; i < 20; i++) {
    await tick();
    await new Promise(r => setTimeout(r, 50));
    const el = document.querySelector(`[data-event-id="${e.id}"]`);
    const shown = calendarStore.events.find(x => x.id === e.id);
    if (el && shown) {
      calendarStore.openPeek(shown, el);
      return;
    }
  }
}

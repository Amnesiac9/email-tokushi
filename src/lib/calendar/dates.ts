// Date maths for the calendar views.  Everything works in local time; the
// backend speaks RFC 3339 UTC, and all-day events are floating dates.

import type { CalendarEvent } from '$lib/api';

export type CalendarView = 'day' | 'workweek' | 'week' | 'month';

export const DAY_MS = 86_400_000;

export function startOfDay(d: Date): Date {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate());
}

/** `n` calendar days later (stays at the same wall-clock time across DST). */
export function addDays(d: Date, n: number): Date {
  const r = new Date(d);
  r.setDate(r.getDate() + n);
  return r;
}

/** `n` months later; the day is clamped (Jan 31 + 1 month = Feb 28). */
export function addMonths(d: Date, n: number): Date {
  const r = new Date(d.getFullYear(), d.getMonth() + n, 1);
  const last = new Date(r.getFullYear(), r.getMonth() + 1, 0).getDate();
  r.setDate(Math.min(d.getDate(), last));
  return r;
}

export function sameDay(a: Date, b: Date): boolean {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
}

/** Whole days from `a` to `b` (both taken at midnight). */
export function daysBetween(a: Date, b: Date): number {
  return Math.round((startOfDay(b).getTime() - startOfDay(a).getTime()) / DAY_MS);
}

/** `YYYY-MM-DD` in local time. */
export function dayKey(d: Date): string {
  const p = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

let cachedFirstDay: number | null = null;

/** First day of the week for the user's locale (0 = Sunday … 6 = Saturday). */
export function firstDayOfWeek(): number {
  if (cachedFirstDay !== null) return cachedFirstDay;
  let first = 0;
  try {
    type WeekInfo = { firstDay?: number };
    const locale = new Intl.Locale(navigator.language) as Intl.Locale & {
      getWeekInfo?: () => WeekInfo;
      weekInfo?: WeekInfo;
    };
    const info = locale.getWeekInfo?.() ?? locale.weekInfo;
    // Intl numbers days 1 (Monday) … 7 (Sunday).
    if (info?.firstDay) first = info.firstDay % 7;
  } catch {
    /* Sunday */
  }
  cachedFirstDay = first;
  return first;
}

export function startOfWeek(d: Date, firstDay = firstDayOfWeek()): Date {
  const day = startOfDay(d);
  return addDays(day, -((day.getDay() - firstDay + 7) % 7));
}

/** Monday to Friday. */
export function isWorkday(d: Date): boolean {
  const day = d.getDay();
  return day >= 1 && day <= 5;
}

/** The days a view shows around `anchor` (month: whole weeks). */
export function viewDays(view: CalendarView, anchor: Date): Date[] {
  const day = startOfDay(anchor);
  const run = (from: Date, n: number) => Array.from({ length: n }, (_, i) => addDays(from, i));
  switch (view) {
    case 'day':
      return [day];
    case 'week':
      return run(startOfWeek(day), 7);
    case 'workweek': {
      // The working days of the week holding `anchor`; on a weekend, the next ones.
      const week = run(startOfWeek(day), 7);
      const from = isWorkday(day) ? week : run(startOfWeek(addDays(day, 7 - ((day.getDay() + 6) % 7))), 7);
      return from.filter(isWorkday);
    }
    case 'month': {
      const first = new Date(day.getFullYear(), day.getMonth(), 1);
      const last = new Date(day.getFullYear(), day.getMonth() + 1, 0);
      const start = startOfWeek(first);
      const weeks = Math.ceil((daysBetween(start, last) + 1) / 7);
      return run(start, weeks * 7);
    }
  }
}

/** Where Previous / Next go from `anchor`. */
export function stepAnchor(view: CalendarView, anchor: Date, by: 1 | -1): Date {
  switch (view) {
    case 'day':
      return addDays(anchor, by);
    case 'week':
    case 'workweek':
      return addDays(anchor, 7 * by);
    case 'month':
      return addMonths(anchor, by);
  }
}

/** Start of an event in local time (all-day: midnight of its date). */
export function eventStart(e: Pick<CalendarEvent, 'start' | 'all_day'>): Date {
  return e.all_day ? floatingDate(e.start) : new Date(e.start);
}

/** End (exclusive) of an event in local time. */
export function eventEnd(e: Pick<CalendarEvent, 'end' | 'all_day'>): Date {
  return e.all_day ? floatingDate(e.end) : new Date(e.end);
}

/** `2026-11-29T00:00:00Z` → local midnight of Nov 29. */
function floatingDate(iso: string): Date {
  const [y, m, d] = iso.slice(0, 10).split('-').map(Number);
  return new Date(y, m - 1, d);
}

/** Shown in the all-day strip: all-day events and timed ones of 24 hours or more. */
export function spansDays(e: CalendarEvent): boolean {
  return e.all_day || eventEnd(e).getTime() - eventStart(e).getTime() >= DAY_MS;
}

// ── Formatting (the user's locale, 12 or 24 hours as it prefers) ────────────

export function formatTime(d: Date): string {
  return d.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
}

/** Hour label for the time grid ("9 AM" / "09"). */
export function formatHour(hour: number): string {
  return new Date(2000, 0, 1, hour).toLocaleTimeString([], { hour: 'numeric' });
}

/** The header title for a view. */
export function viewTitle(view: CalendarView, days: Date[], anchor: Date): string {
  if (view === 'month') return anchor.toLocaleDateString([], { month: 'long', year: 'numeric' });
  const first = days[0];
  const last = days[days.length - 1];
  if (days.length === 1) {
    return first.toLocaleDateString([], { weekday: 'long', month: 'long', day: 'numeric', year: 'numeric' });
  }
  if (first.getFullYear() !== last.getFullYear()) {
    const f: Intl.DateTimeFormatOptions = { month: 'short', day: 'numeric', year: 'numeric' };
    return `${first.toLocaleDateString([], f)} – ${last.toLocaleDateString([], f)}`;
  }
  if (first.getMonth() !== last.getMonth()) {
    const f: Intl.DateTimeFormatOptions = { month: 'short', day: 'numeric' };
    return `${first.toLocaleDateString([], f)} – ${last.toLocaleDateString([], f)}, ${last.getFullYear()}`;
  }
  return `${first.toLocaleDateString([], { month: 'long', day: 'numeric' })} – ${last.getDate()}, ${last.getFullYear()}`;
}

/** "today at 1:00 PM", "tomorrow at …", "Thu, Dec 31 at …": when a suggested meeting would be. */
export function describeSoon(start: Date, today: Date): string {
  const days = daysBetween(today, start);
  const day = days === 0 ? 'today' : days === 1 ? 'tomorrow' : start.toLocaleDateString([], { weekday: 'short', month: 'short', day: 'numeric' });
  return `${day} at ${formatTime(start)}`;
}

/** "Tuesday, December 1" and the time range, for the event peek. */
export function describeWhen(e: CalendarEvent): string {
  const start = eventStart(e);
  const end = eventEnd(e);
  const date = (d: Date) => d.toLocaleDateString([], { weekday: 'long', month: 'long', day: 'numeric' });
  if (e.all_day) {
    const last = addDays(end, -1);
    return daysBetween(start, last) <= 0 ? `${date(start)} · All day` : `${date(start)} – ${date(last)}`;
  }
  if (sameDay(start, end) || (end.getTime() === startOfDay(end).getTime() && daysBetween(start, end) === 1)) {
    return `${date(start)} · ${formatTime(start)} – ${formatTime(end)}`;
  }
  return `${date(start)} ${formatTime(start)} – ${date(end)} ${formatTime(end)}`;
}

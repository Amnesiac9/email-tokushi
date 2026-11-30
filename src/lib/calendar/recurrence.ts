// Repeat patterns: the presets in the editor's Repeat menu, and how a
// pattern reads ("Every 2 weeks on Tuesday and Thursday").

import type { DayOfWeek, Recurrence, WeekOfMonth } from '$lib/api';

export const DAYS: DayOfWeek[] = ['sunday', 'monday', 'tuesday', 'wednesday', 'thursday', 'friday', 'saturday'];
export const WEEKS: WeekOfMonth[] = ['first', 'second', 'third', 'fourth', 'last'];
const WEEKDAYS: DayOfWeek[] = ['monday', 'tuesday', 'wednesday', 'thursday', 'friday'];

/** `date` is a local Date (the event's first day). */
export function dayOf(date: Date): DayOfWeek {
  return DAYS[date.getDay()];
}

/** Which week of its month a date is in ("the third Tuesday"; the last one counts as last). */
export function weekOf(date: Date): WeekOfMonth {
  const nextWeek = new Date(date.getFullYear(), date.getMonth(), date.getDate() + 7);
  if (nextWeek.getMonth() !== date.getMonth()) return 'last';
  return WEEKS[Math.min(3, Math.floor((date.getDate() - 1) / 7))];
}

export function dayName(day: DayOfWeek, style: 'long' | 'short' = 'long'): string {
  // 2023-01-01 was a Sunday.
  return new Date(2023, 0, 1 + DAYS.indexOf(day)).toLocaleDateString([], { weekday: style });
}

function monthName(month: number): string {
  return new Date(2023, month - 1, 1).toLocaleDateString([], { month: 'long' });
}

const base = (frequency: Recurrence['frequency']): Recurrence => ({
  frequency, interval: 1, days_of_week: [], day_of_month: null, week_of_month: null, month: null, until: null, count: null,
});

export type PresetId = 'none' | 'daily' | 'weekdays' | 'weekly' | 'monthly_date' | 'monthly_day' | 'yearly' | 'custom';

export interface Preset {
  id:    PresetId;
  label: string;
  make?: () => Recurrence;
}

/** The Repeat menu for an event starting on `start` (local date). */
export function presets(start: Date): Preset[] {
  const day = dayOf(start);
  const week = weekOf(start);
  return [
    { id: 'none', label: "Doesn't repeat" },
    { id: 'daily', label: 'Every day', make: () => base('daily') },
    { id: 'weekdays', label: 'Every weekday (Mon–Fri)', make: () => ({ ...base('weekly'), days_of_week: [...WEEKDAYS] }) },
    { id: 'weekly', label: `Every week on ${dayName(day)}`, make: () => ({ ...base('weekly'), days_of_week: [day] }) },
    { id: 'monthly_date', label: `Every month on day ${start.getDate()}`, make: () => ({ ...base('monthly'), day_of_month: start.getDate() }) },
    {
      id: 'monthly_day',
      label: `Every month on the ${week} ${dayName(day)}`,
      make: () => ({ ...base('monthly'), days_of_week: [day], week_of_month: week }),
    },
    {
      id: 'yearly',
      label: `Every year on ${start.toLocaleDateString([], { month: 'long', day: 'numeric' })}`,
      make: () => ({ ...base('yearly'), day_of_month: start.getDate(), month: start.getMonth() + 1 }),
    },
    { id: 'custom', label: 'Custom…' },
  ];
}

const same = (a: DayOfWeek[], b: DayOfWeek[]) => a.length === b.length && a.every(d => b.includes(d));

/** The preset a pattern matches (ignoring its end), else custom. */
export function presetOf(r: Recurrence | null, start: Date): PresetId {
  if (!r) return 'none';
  for (const p of presets(start)) {
    if (!p.make) continue;
    const m = p.make();
    if (
      m.frequency === r.frequency && r.interval === 1 && same(m.days_of_week, r.days_of_week) &&
      (m.day_of_month ?? null) === (r.day_of_month ?? null) && (m.week_of_month ?? null) === (r.week_of_month ?? null) &&
      (m.month ?? null) === (r.month ?? null)
    ) return p.id;
  }
  return 'custom';
}

function list(words: string[]): string {
  return words.length <= 1 ? words.join('') : `${words.slice(0, -1).join(', ')} and ${words[words.length - 1]}`;
}

/** "Every 2 weeks on Tuesday and Thursday, until Mar 31, 2027". */
export function describe(r: Recurrence): string {
  const n = r.interval > 1 ? r.interval : null;
  const unit = { daily: 'day', weekly: 'week', monthly: 'month', yearly: 'year' }[r.frequency];
  let text = n ? `Every ${n} ${unit}s` : `Every ${unit}`;
  const days = [...r.days_of_week].sort((a, b) => (DAYS.indexOf(a) + 6) % 7 - (DAYS.indexOf(b) + 6) % 7);
  if (r.frequency === 'weekly' && days.length) {
    text = same(days, WEEKDAYS) && !n ? 'Every weekday' : `${text} on ${list(days.map(d => dayName(d)))}`;
  } else if ((r.frequency === 'monthly' || r.frequency === 'yearly') && r.week_of_month && days.length) {
    text += ` on the ${r.week_of_month} ${dayName(days[0])}`;
    if (r.frequency === 'yearly' && r.month) text += ` of ${monthName(r.month)}`;
  } else if (r.frequency === 'monthly' && r.day_of_month) {
    text += ` on day ${r.day_of_month}`;
  } else if (r.frequency === 'yearly' && r.day_of_month && r.month) {
    text += ` on ${monthName(r.month)} ${r.day_of_month}`;
  }
  if (r.until) {
    const [y, m, d] = r.until.split('-').map(Number);
    text += `, until ${new Date(y, m - 1, d).toLocaleDateString([], { month: 'short', day: 'numeric', year: 'numeric' })}`;
  } else if (r.count) {
    text += `, ${r.count} times`;
  }
  return text;
}

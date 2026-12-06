// The calendar's filter (the funnel in its header): which events show.
// Within a section the checked choices add up ("Busy or Tentative"); the
// sections narrow each other ("Meetings that are Online").  A section with
// nothing checked doesn't filter.

import type { CalendarEvent, ShowAs } from '$lib/api';

export type EventType = 'meeting' | 'appointment';
export type EventPlace = 'online' | 'in_person';
export type EventRepeat = 'recurring' | 'single';
export type MyResponse = 'accepted' | 'tentative' | 'not_responded' | 'declined';

export interface EventFilter {
  types:      EventType[];
  places:     EventPlace[];
  repeats:    EventRepeat[];
  responses:  MyResponse[];
  showAs:     ShowAs[];
  categories: string[];
}

export const NO_FILTER: EventFilter = { types: [], places: [], repeats: [], responses: [], showAs: [], categories: [] };

export const FILTER_SECTIONS = {
  types:     { title: 'Type', options: [['meeting', 'Meetings'], ['appointment', 'Appointments']] },
  places:    { title: 'Where', options: [['online', 'Online'], ['in_person', 'In person']] },
  repeats:   { title: 'Repeats', options: [['recurring', 'Recurring'], ['single', 'One-time']] },
  responses: {
    title: 'My response',
    options: [['accepted', 'Accepted'], ['tentative', 'Tentative'], ['not_responded', 'Not responded'], ['declined', 'Declined']],
  },
  showAs: {
    title: 'Show as',
    options: [['busy', 'Busy'], ['tentative', 'Tentative'], ['free', 'Free'], ['away', 'Away'], ['working_elsewhere', 'Working elsewhere']],
  },
} as const satisfies Partial<Record<keyof EventFilter, { title: string; options: readonly (readonly [string, string])[] }>>;

export function filterActive(f: EventFilter): boolean {
  return Object.values(f).some(list => list.length > 0);
}

/** A meeting has other people in it; an appointment is just yours. */
export function typeOf(e: CalendarEvent): EventType {
  return e.attendees.length > 0 || (!e.is_organizer && !!e.organizer) ? 'meeting' : 'appointment';
}

/** Online with a join link; in person with a place and no link; else neither. */
function placeOf(e: CalendarEvent): EventPlace | null {
  if (e.online_url) return 'online';
  return e.location.trim() ? 'in_person' : null;
}

/** Your own events count as accepted. */
function responseOf(e: CalendarEvent): MyResponse {
  return e.my_response === 'organizer' || e.my_response === 'none' ? 'accepted' : e.my_response;
}

export function matchesFilter(e: CalendarEvent, f: EventFilter): boolean {
  const place = placeOf(e);
  return (f.types.length === 0 || f.types.includes(typeOf(e)))
    && (f.places.length === 0 || (place !== null && f.places.includes(place)))
    && (f.repeats.length === 0 || f.repeats.includes(e.series_id ? 'recurring' : 'single'))
    && (f.responses.length === 0 || f.responses.includes(responseOf(e)))
    && (f.showAs.length === 0 || f.showAs.includes(e.show_as === 'unknown' ? 'busy' : e.show_as))
    && (f.categories.length === 0 || e.categories.some(c => f.categories.includes(c)));
}

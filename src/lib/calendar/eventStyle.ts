// How an event looks: shared by the time grid, month view and peek.

import type { CalendarEvent, ResponseStatus, ShowAs } from '$lib/api';

export function eventTitle(e: CalendarEvent): string {
  return e.title.trim() || '(No title)';
}

/** Class names for an event's state (styled in each view). */
export function eventClasses(e: CalendarEvent): string {
  const classes: string[] = [];
  if (e.is_cancelled) classes.push('cancelled');
  if (e.my_response === 'declined') classes.push('declined');
  if (e.my_response === 'not_responded') classes.push('unanswered');
  if (e.my_response === 'tentative' || e.show_as === 'tentative') classes.push('tentative');
  if (e.show_as === 'free') classes.push('free');
  if (e.show_as === 'away') classes.push('away');
  return classes.join(' ');
}

export const RESPONSE_LABELS: Record<ResponseStatus, string> = {
  none:          '',
  organizer:     "You're the organizer",
  accepted:      'Accepted',
  tentative:     'Tentatively accepted',
  declined:      'Declined',
  not_responded: 'Not responded yet',
};

export const SHOW_AS_LABELS: Record<ShowAs, string> = {
  free:              'Free',
  tentative:         'Tentative',
  busy:              'Busy',
  away:              'Away',
  working_elsewhere: 'Working elsewhere',
  unknown:           '',
};

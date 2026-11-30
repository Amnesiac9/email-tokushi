// Where events go: side by side in a day column when they overlap, and in
// lanes across days for all-day (and multi-day) events.

import type { CalendarEvent } from '$lib/api';
import { addDays, daysBetween, eventEnd, eventStart, spansDays, startOfDay } from './dates';

/** Shortest block drawn in the time grid, in minutes (so a title fits). */
const MIN_BLOCK_MINUTES = 20;

export interface TimedBlock {
  event: CalendarEvent;
  /** Minutes from the day's midnight. */
  top:    number;
  bottom: number;
  /** Fraction of the column width. */
  left:   number;
  width:  number;
  /** It starts before or ends after this day. */
  continuesBefore: boolean;
  continuesAfter:  boolean;
}

/** Timed events (not all-day) of `day`, laid out side by side where they overlap. */
export function layoutDay(events: CalendarEvent[], day: Date): TimedBlock[] {
  const dayStart = startOfDay(day).getTime();
  const dayEnd = addDays(startOfDay(day), 1).getTime();
  const minutes = (t: number) => (t - dayStart) / 60_000;
  const dayMinutes = minutes(dayEnd);

  const pieces = events
    .filter(e => !spansDays(e))
    .map(e => {
      const start = eventStart(e).getTime();
      const end = Math.max(eventEnd(e).getTime(), start);
      return { e, start, end };
    })
    .filter(({ start, end }) => start < dayEnd && (end > dayStart || (end === start && start >= dayStart)))
    .map(({ e, start, end }) => {
      const top = Math.min(Math.max(0, minutes(start)), dayMinutes - MIN_BLOCK_MINUTES);
      const bottom = Math.min(dayMinutes, Math.max(minutes(end), top + MIN_BLOCK_MINUTES));
      // Overlap goes by the real times: a 15-minute event drawn taller
      // doesn't push the next one aside.
      const busyUntil = Math.min(dayMinutes, Math.max(minutes(end), top + 1));
      return { event: e, top, bottom, busyUntil, start, end };
    })
    .sort((a, b) => a.top - b.top || b.busyUntil - a.busyUntil);

  const blocks: TimedBlock[] = [];
  // Clusters: runs of events that overlap one another, directly or through others.
  let cluster: { piece: (typeof pieces)[number]; col: number }[] = [];
  let clusterEnd = -1;
  let columns: number[] = [];

  const flush = () => {
    const count = columns.length;
    for (const { piece, col } of cluster) {
      // Grow to the right across columns that are free for this event's whole span.
      let span = 1;
      while (
        col + span < count &&
        !cluster.some(o => o.col === col + span && o.piece.top < piece.busyUntil && o.piece.busyUntil > piece.top)
      ) span++;
      blocks.push({
        event: piece.event,
        top: piece.top,
        bottom: piece.bottom,
        left: col / count,
        width: span / count,
        continuesBefore: piece.start < dayStart,
        continuesAfter: piece.end > dayEnd,
      });
    }
    cluster = [];
    columns = [];
    clusterEnd = -1;
  };

  for (const piece of pieces) {
    if (cluster.length && piece.top >= clusterEnd) flush();
    let col = columns.findIndex(end => end <= piece.top);
    if (col === -1) {
      col = columns.length;
      columns.push(piece.busyUntil);
    } else {
      columns[col] = piece.busyUntil;
    }
    cluster.push({ piece, col });
    clusterEnd = Math.max(clusterEnd, piece.busyUntil);
  }
  if (cluster.length) flush();
  return blocks;
}

export interface SpanBar {
  event: CalendarEvent;
  /** Index of the first and last visible day it covers. */
  from:  number;
  to:    number;
  lane:  number;
  continuesBefore: boolean;
  continuesAfter:  boolean;
}

/**
 * Events across `days` (consecutive), packed into lanes, earliest first.
 * The all-day strip takes all-day and 24 h+ events; a month row (`all`)
 * takes every event, shorter ones on their first day only.
 */
export function layoutSpans(events: CalendarEvent[], days: Date[], all = false): SpanBar[] {
  if (!days.length) return [];
  const first = startOfDay(days[0]);
  const count = days.length;
  const items = events
    .filter(e => all || spansDays(e))
    .map(e => {
      const start = eventStart(e);
      // The last day it covers (an end at midnight belongs to the day before).
      const end = eventEnd(e);
      const lastMoment = end.getTime() > start.getTime() ? new Date(end.getTime() - 1) : start;
      const from = daysBetween(first, start);
      const to = spansDays(e) ? daysBetween(first, lastMoment) : from;
      return { e, from, to, start: start.getTime() };
    })
    .filter(({ from, to }) => to >= 0 && from < count)
    .sort((a, b) =>
      a.from - b.from ||
      Number(spansDays(b.e)) - Number(spansDays(a.e)) ||
      (b.to - b.from) - (a.to - a.from) ||
      a.start - b.start);

  const lanes: number[] = [];
  return items.map(({ e, from, to }) => {
    const shownFrom = Math.max(0, from);
    const shownTo = Math.min(count - 1, to);
    let lane = lanes.findIndex(end => end < shownFrom);
    if (lane === -1) {
      lane = lanes.length;
      lanes.push(shownTo);
    } else {
      lanes[lane] = shownTo;
    }
    return { event: e, from: shownFrom, to: shownTo, lane, continuesBefore: from < 0, continuesAfter: to >= count };
  });
}

/** Number of lanes `bars` use. */
export function laneCount(bars: SpanBar[]): number {
  return bars.reduce((n, b) => Math.max(n, b.lane + 1), 0);
}

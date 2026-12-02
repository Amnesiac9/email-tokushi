// Grouping and timestamp formatting for the message list (pure functions).

import type { MessageSort, MessageSummary } from '$lib/api';

export interface MessageGroup {
  /** Stable across re-renders and days (used to remember collapsed groups). */
  key:      string;
  /** Header text; null for a list shown without headers. */
  label:    string | null;
  messages: MessageSummary[];
}

const DAY_MS = 86_400_000;

function startOfDay(d: Date): Date {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate());
}

function addDays(d: Date, days: number): Date {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() + days);
}

/** First day of the week for the user's locale (0 = Sunday). */
export function localeWeekStart(): number {
  try {
    type WeekInfo = { firstDay: number };
    const locale = new Intl.Locale(navigator.language) as Intl.Locale & {
      getWeekInfo?: () => WeekInfo;
      weekInfo?: WeekInfo;
    };
    const info = locale.getWeekInfo?.() ?? locale.weekInfo;
    if (info?.firstDay) return info.firstDay % 7; // 1 = Monday … 7 = Sunday
  } catch {
    /* fall through */
  }
  return 0;
}

interface Bucket {
  key:   string;
  label: string;
  from:  Date;
}

/**
 * Date buckets, newest first.  A message belongs to the first bucket whose
 * start it is on or after; buckets that overlap an earlier one just end up
 * empty, so groups stay contiguous in either date order.
 */
function recentBuckets(now: Date, weekStart: number): Bucket[] {
  const today = startOfDay(now);
  const thisWeek = addDays(today, -((today.getDay() - weekStart + 7) % 7));
  return [
    { key: 'today',      label: 'Today',      from: today },
    { key: 'yesterday',  label: 'Yesterday',  from: addDays(today, -1) },
    { key: 'this-week',  label: 'This week',  from: thisWeek },
    { key: 'last-week',  label: 'Last week',  from: addDays(thisWeek, -7) },
    { key: 'this-month', label: 'This month', from: new Date(today.getFullYear(), today.getMonth(), 1) },
    { key: 'last-month', label: 'Last month', from: new Date(today.getFullYear(), today.getMonth() - 1, 1) },
  ];
}

/** Bucket for one date: a recent bucket, then month names for the last year, then years. */
function dateBucket(date: Date, now: Date, recent: Bucket[]): { key: string; label: string } {
  for (const b of recent) {
    if (date >= b.from) return b;
  }
  const yearAgo = new Date(now.getFullYear() - 1, now.getMonth(), 1);
  if (date >= yearAgo) {
    const month = date.toLocaleDateString([], { month: 'long' });
    const label = date.getFullYear() === now.getFullYear() ? month : `${month} ${date.getFullYear()}`;
    return { key: `month-${date.getFullYear()}-${date.getMonth()}`, label };
  }
  return { key: `year-${date.getFullYear()}`, label: String(date.getFullYear()) };
}

/** A list row: a conversation's messages in the open folder, in list order (newest first by default). */
export interface ConversationRow {
  /** The message the row shows (first in list order). */
  head:    MessageSummary;
  /** Its conversation's messages in this list, `head` first. */
  members: MessageSummary[];
  /** Any of its messages is pinned: the row stays under Pinned. */
  pinned:  boolean;
}

/** The list's order without pinned-first (as the backend sorts). */
export function compareMessages(sort: MessageSort): (a: MessageSummary, b: MessageSummary) => number {
  const time = (m: MessageSummary) => Date.parse(m.date) || 0;
  const newest = (a: MessageSummary, b: MessageSummary) => time(b) - time(a) || b.id - a.id;
  // SQLite's lower() folds ASCII only.
  const fold = (v: string) => v.replace(/[A-Z]/g, c => c.toLowerCase());
  const text = (f: (m: MessageSummary) => string) => (a: MessageSummary, b: MessageSummary) => {
    const x = fold(f(a)), y = fold(f(b));
    return x < y ? -1 : x > y ? 1 : newest(a, b);
  };
  switch (sort) {
    case 'newest':  return newest;
    case 'oldest':  return (a, b) => -newest(a, b);
    case 'sender':  return text(m => m.from_name.trim() || m.from_address);
    case 'subject': return text(m => m.subject);
  }
}

/**
 * Fold the list into conversations, pinned ones first, each
 * showing its messages in list order: new mail in a pinned conversation
 * becomes its head.  Sorted here too, as pins change without a reload.
 */
export function groupConversations(
  messages: MessageSummary[],
  sort: MessageSort,
  isPinned: (m: MessageSummary) => boolean,
): ConversationRow[] {
  const rows: ConversationRow[] = [];
  const byConversation = new Map<string, ConversationRow>();
  // Conversation ids are only unique within an account.
  const key = (m: MessageSummary) => (m.conversation_id ? `${m.account_id}\u0000${m.conversation_id}` : null);
  for (const m of messages) {
    const k = key(m);
    const row = k ? byConversation.get(k) : undefined;
    if (row) {
      row.members.push(m);
      row.pinned ||= isPinned(m);
      continue;
    }
    const added = { head: m, members: [m], pinned: isPinned(m) };
    rows.push(added);
    if (k) byConversation.set(k, added);
  }
  const compare = compareMessages(sort);
  for (const row of rows) {
    if (row.members.length > 1) {
      row.members.sort(compare);
      row.head = row.members[0];
    }
  }
  return sortRows(rows, sort);
}

/** Pinned rows first, then by their heads in list order. */
export function sortRows(rows: ConversationRow[], sort: MessageSort): ConversationRow[] {
  const compare = compareMessages(sort);
  return rows.sort((a, b) => Number(b.pinned) - Number(a.pinned) || compare(a.head, b.head));
}

export function senderName(m: MessageSummary): string {
  return m.from_name.trim() || m.from_address || '(unknown sender)';
}

/**
 * Split an already-sorted list into consecutive groups: by date for the date
 * sorts, by sender for the sender sort, and one headerless group otherwise.
 */
export function groupMessages(
  messages: MessageSummary[],
  sort: MessageSort,
  now: Date,
  weekStart = localeWeekStart(),
): MessageGroup[] {
  if (sort === 'subject') {
    return messages.length ? [{ key: 'all', label: null, messages }] : [];
  }

  const recent = recentBuckets(now, weekStart);
  const bucketOf = (m: MessageSummary) => {
    if (sort === 'sender') {
      const name = senderName(m);
      return { key: `from-${name.toLowerCase()}`, label: name };
    }
    return dateBucket(new Date(m.date), now, recent);
  };

  const groups: MessageGroup[] = [];
  const seen = new Map<string, number>();
  let lastKey: string | null = null;
  for (const m of messages) {
    const { key, label } = bucketOf(m);
    if (key === lastKey) {
      groups[groups.length - 1].messages.push(m);
      continue;
    }
    lastKey = key;
    // Keys must be unique for keyed rendering, even if a bucket recurs.
    const n = seen.get(key) ?? 0;
    seen.set(key, n + 1);
    groups.push({ key: n ? `${key}#${n}` : key, label, messages: [m] });
  }
  return groups;
}

// ── Timestamps ─────────────────────────────────────────────────────────────

function time(d: Date): string {
  return d.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
}

function dayMonth(d: Date, now: Date): string {
  return d.toLocaleDateString([], {
    month: 'short',
    day:   'numeric',
    year:  d.getFullYear() === now.getFullYear() ? undefined : 'numeric',
  });
}

/**
 * List timestamp.  Relative: "3:42 PM" today, "Thu 3:42 PM" within the last
 * week, then "Nov 3" (plus the year if it isn't this year).  Absolute:
 * "Nov 3 at 3:42 PM".
 */
export function formatListDate(iso: string, format: 'relative' | 'absolute', now: Date): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '';
  const today = startOfDay(now);
  if (d >= today && d.getTime() < today.getTime() + DAY_MS) return time(d);

  if (format === 'absolute') return `${dayMonth(d, now)} at ${time(d)}`;

  if (d >= addDays(today, -6) && d < today) {
    return `${d.toLocaleDateString([], { weekday: 'short' })} ${time(d)}`;
  }
  return dayMonth(d, now);
}

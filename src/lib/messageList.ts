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

/** A list row: a conversation's messages in the open folder, newest (or pinned) first. */
export interface ConversationRow {
  /** The message the row shows (first in list order). */
  head:    MessageSummary;
  /** Its conversation's messages in this list, `head` first. */
  members: MessageSummary[];
}

/**
 * Fold an already-sorted list into conversations.  Each conversation sits
 * where its first message is, so later (older) ones join that row.
 */
export function groupConversations(messages: MessageSummary[]): ConversationRow[] {
  const rows: ConversationRow[] = [];
  const byConversation = new Map<string, ConversationRow>();
  // Conversation ids are only unique within an account.
  const key = (m: MessageSummary) => (m.conversation_id ? `${m.account_id}\u0000${m.conversation_id}` : null);
  for (const m of messages) {
    const k = key(m);
    const row = k ? byConversation.get(k) : undefined;
    if (row) {
      row.members.push(m);
      continue;
    }
    const added = { head: m, members: [m] };
    rows.push(added);
    if (k) byConversation.set(k, added);
  }
  return rows;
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

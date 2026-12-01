// Messages handed to the outbox: the countdown before an account's delayed
// send (Cancel puts the draft back), sending, sent and failed (the draft
// comes back with the error).  Shown in toasts (OutboxToasts) and, for
// replies, in their conversation in the list (ThreadMessages).

import { api, BackendError, errorMessage, type ApiError, type MessageSummary, type OutboxItem, type OutgoingInput } from '$lib/api';
import type { Draft } from '$lib/stores/draft.svelte';

export interface Outgoing {
  /** The backend's item; a stand-in with `id` '' until `send_message` answers. */
  item:        OutboxItem;
  /** The draft as it was sent, to reopen (null: queued before a restart). */
  draft:       Draft | null;
  /** When it was handed over (ms), for the countdown. */
  queuedAt:    number;
  /** When it was sent (ms). */
  sentAt?:     number;
  /** Scheduled in this session: "Scheduled for …" shows until then (ms). */
  announceUntil?: number;
  cancelling?: boolean;
  /** Its toast was closed. */
  dismissed?:  boolean;
}

/** How long "Sent" shows in a toast. */
const SENT_TOAST_MS = 3000;
/** How long "Scheduled for …" shows in a toast. */
const SCHEDULED_TOAST_MS = 8000;
/** How long a sent reply stands in for the server's copy in its conversation. */
const STAND_IN_MS = 3 * 60_000;
/** A server copy dated this much before the send still counts as it (clock skew). */
const SKEW_MS = 2 * 60_000;

const RANK: Record<OutboxItem['status'], number> = { queued: 0, sending: 1, sent: 2, failed: 2 };

/** What to tell the user about a failed send. */
export function sendProblem(error: ApiError | null): string {
  if (error?.kind === 'auth') return "It wasn't sent: the account needs you to sign in again (Settings → the account → Sign in again).";
  if (error?.kind === 'network') return "It wasn't sent. Check your connection and try again.";
  return "It wasn't sent.";
}

/** When a scheduled message goes: "Tomorrow, 8:00 AM", "Tue, 8:00 AM", "Dec 9, 8:00 AM". */
export function whenLabel(iso: string, now = new Date()): string {
  const at = new Date(iso);
  const time = at.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  const day = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const days = Math.round((day(at) - day(now)) / 86_400_000);
  if (days === 0) return `Today, ${time}`;
  if (days === 1) return `Tomorrow, ${time}`;
  if (days > 1 && days < 7) return `${at.toLocaleDateString([], { weekday: 'short' })}, ${time}`;
  const year = at.getFullYear() === now.getFullYear() ? undefined : 'numeric';
  return `${at.toLocaleDateString([], { month: 'short', day: 'numeric', year })}, ${time}`;
}

/** Whether an entry waits for a time chosen with Send later. */
export function isScheduled(o: Outgoing): boolean {
  return o.item.scheduled && o.item.status === 'queued';
}

/** The key the list and toasts use for an entry. */
export function outgoingKey(o: Outgoing): string {
  return o.item.draft_id ?? o.item.id;
}

class OutboxStore {
  list = $state<Outgoing[]>([]);
  /** Ticks while something counts down or was just sent. */
  now  = $state(Date.now());
  /** A cancel or a change of time that failed (shown until closed). */
  problem = $state<string | null>(null);

  private ticker: ReturnType<typeof setInterval> | null = null;
  /** `send_message` calls in flight, by draft id (Cancel may need their id). */
  private calls = new Map<string, Promise<OutboxItem | null>>();
  private returnDraft: ((o: Outgoing) => void | Promise<void>) | null = null;
  private started = false;

  /**
   * Entries with a toast: counting down, just scheduled, sending, just
   * sent, or failed (until closed).
   */
  toasts = $derived(this.list.filter(o => {
    if (o.dismissed) return false;
    if (isScheduled(o)) return this.now < (o.announceUntil ?? 0);
    return o.item.status !== 'sent' || this.now - (o.sentAt ?? 0) < SENT_TOAST_MS;
  }));

  /** Messages waiting for a time chosen with Send later, soonest first. */
  scheduled = $derived(this.list.filter(isScheduled).sort((a, b) => a.item.send_at.localeCompare(b.item.send_at)));

  /** Where cancelled and failed messages' drafts go back to (the draft store). */
  onReturn(cb: (o: Outgoing) => void | Promise<void>) {
    this.returnDraft = cb;
  }

  /** Follow the outbox (at startup): what's waiting from before, and changes. */
  async init() {
    if (this.started) return;
    this.started = true;
    await api.onEvent(event => {
      if (event.type === 'outbox_changed') this.apply(event.item);
    });
    try {
      for (const item of await api.listOutbox()) this.apply(item);
    } catch (e) {
      console.error('[outbox] list failed:', e);
    }
  }

  /** Hand a draft's message over (it goes at `input.send_at`). */
  async send(draft: Draft, input: OutgoingInput) {
    const standIn: OutboxItem = {
      id:          '',
      account_id:  input.account_id,
      draft_id:    draft.id,
      reply_to_id: input.reply_to_id,
      is_reply:    !!input.in_reply_to,
      to_address:  input.to_address,
      subject:     input.subject,
      preview:     input.body_text.replace(/\s+/g, ' ').trim().slice(0, 200),
      send_at:     input.send_at ?? new Date().toISOString(),
      scheduled:   !!input.scheduled,
      on_server:   false,
      status:      'queued',
      error:       null,
    };
    // A new try replaces a failed one.
    const queuedAt = Date.now();
    this.list = [...this.list.filter(o => o.item.draft_id !== draft.id), {
      item: standIn, draft, queuedAt, announceUntil: standIn.scheduled ? queuedAt + SCHEDULED_TOAST_MS : undefined,
    }];
    this.tick();
    const call = api.sendMessage(input).catch(e => {
      this.apply({ ...standIn, status: 'failed', error: apiError(e) });
      return null;
    });
    this.calls.set(draft.id, call);
    const item = await call;
    this.calls.delete(draft.id);
    if (item) this.apply(item);
  }

  /** Stop a message before it goes; `true` when it was taken back (its draft is back too). */
  async cancel(o: Outgoing): Promise<boolean> {
    if (o.item.status !== 'queued' || o.cancelling) return false;
    o.cancelling = true;
    try {
      const id = o.item.id || (await this.calls.get(o.item.draft_id ?? ''))?.id;
      if (!id || !(await api.cancelSend(id))) return false;
      const key = outgoingKey(o);
      this.list = this.list.filter(x => outgoingKey(x) !== key);
      await this.returnDraft?.(o);
      return true;
    } catch (e) {
      this.problem = `Couldn't take back "${o.item.subject || '(no subject)'}": ${errorMessage(e)}`;
      return false;
    } finally {
      o.cancelling = false;
    }
  }

  /** Send a waiting message at another time; `false` when it's too late. */
  async reschedule(o: Outgoing, at: Date): Promise<boolean> {
    if (o.item.status !== 'queued' || o.cancelling) return false;
    o.cancelling = true;
    try {
      const id = o.item.id || (await this.calls.get(o.item.draft_id ?? ''))?.id;
      const item = id ? await api.rescheduleSend(id, at.toISOString()) : null;
      if (!item) return false;
      this.apply(item);
      return true;
    } catch (e) {
      this.problem = `Couldn't change when "${o.item.subject || '(no subject)'}" goes: ${errorMessage(e)}`;
      return false;
    } finally {
      o.cancelling = false;
    }
  }

  /** Close a toast (a failed message's entry goes; its draft is in Drafts). */
  dismiss(o: Outgoing) {
    if (o.item.status === 'failed') this.list = this.list.filter(x => x !== o);
    else o.dismissed = true;
  }

  /** Seconds until a queued message goes. */
  secondsLeft(o: Outgoing): number {
    return Math.max(0, Math.ceil((Date.parse(o.item.send_at) - this.now) / 1000));
  }

  /** How much of the wait is left (1 → 0). */
  waitLeft(o: Outgoing): number {
    const total = Date.parse(o.item.send_at) - o.queuedAt;
    if (!(total > 0)) return 0;
    return Math.min(1, Math.max(0, (Date.parse(o.item.send_at) - this.now) / total));
  }

  /**
   * Replies to messages in `thread` that aren't in it yet: waiting, sending,
   * failed, or sent until the server's copy shows up (`mine` tells yours).
   */
  standIns(thread: MessageSummary[], mine: (m: MessageSummary) => boolean): Outgoing[] {
    if (this.list.length === 0) return [];
    const ids = new Set(thread.map(m => m.id));
    return this.list.filter(o => {
      const { item } = o;
      if (!item.is_reply || item.reply_to_id === null || !ids.has(item.reply_to_id)) return false;
      if (item.status !== 'sent') return true;
      const since = (o.sentAt ?? 0) - SKEW_MS;
      return !thread.some(m => mine(m) && Date.parse(m.date) >= since);
    });
  }

  /** Take in the backend's view of an item. */
  private apply(item: OutboxItem) {
    let o = (item.id ? this.list.find(x => x.item.id === item.id) : undefined)
      ?? this.list.find(x => !x.item.id && !!item.draft_id && x.item.draft_id === item.draft_id);
    if (!o) {
      // Queued before a restart.
      this.list = [...this.list, { item, draft: null, queuedAt: Date.now() }];
      o = this.list[this.list.length - 1];
    } else if (RANK[item.status] < RANK[o.item.status]) {
      // `send_message` answered after the events: only its id is news.
      o.item.id = item.id;
      return;
    } else {
      o.item = item;
    }
    if (item.status === 'sent') {
      o.sentAt = Date.now();
      const id = item.id;
      setTimeout(() => { this.list = this.list.filter(x => x.item.id !== id); }, STAND_IN_MS);
    } else if (item.status === 'failed') {
      this.returnDraft?.(o);
    }
    this.tick();
  }

  /** Keep `now` current while a countdown or a "Sent" toast is showing. */
  private tick() {
    this.now = Date.now();
    if (this.ticker) return;
    this.ticker = setInterval(() => {
      this.now = Date.now();
      const busy = this.list.some(o =>
        (o.item.status === 'queued' && (!o.item.scheduled || this.now < (o.announceUntil ?? 0)))
        || o.item.status === 'sending'
        || (o.item.status === 'sent' && this.now - (o.sentAt ?? 0) < SENT_TOAST_MS));
      if (!busy && this.ticker) {
        clearInterval(this.ticker);
        this.ticker = null;
      }
    }, 200);
  }
}

function apiError(e: unknown): ApiError {
  return e instanceof BackendError
    ? { kind: e.kind, message: e.message }
    : { kind: 'other', message: e instanceof Error ? e.message : String(e) };
}

export const outboxStore = new OutboxStore();

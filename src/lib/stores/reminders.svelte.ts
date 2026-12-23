// Reminders that came due: shown until they expire, are snoozed or dismissed.

import { api, errorMessage, type ReminderNotice } from '$lib/api';
import { eventEnd } from '$lib/calendar/dates';

type ActiveReminder = ReminderNotice & { expiresAt: number };

/** Keep timed meetings joinable through their end, without pinning all-day events. */
function expiresAt(r: ReminderNotice, now: number): number {
  const end = eventEnd(r).getTime();
  const timeout = now + 5 * 60_000;
  if (!Number.isFinite(end)) return timeout;
  return r.all_day ? Math.min(end, timeout) : end;
}

class ReminderStore {
  active = $state<ActiveReminder[]>([]);
  now = $state(Date.now());
  error = $state<string | null>(null);
  private started = false;

  /** Follow reminders from the backend.  Once, at startup. */
  async init() {
    if (this.started) return;
    this.started = true;
    await api.onEvent(event => {
      if (event.type !== 'reminders') return;
      this.now = Date.now();
      const active = new Map(this.active.map(r => [r.event_id, r]));
      for (const r of event.reminders) {
        const previous = active.get(r.event_id);
        if (previous && previous.start === r.start && previous.end === r.end) continue;
        active.set(r.event_id, { ...r, expiresAt: expiresAt(r, this.now) });
      }
      this.active = [...active.values()].filter(r => r.expiresAt > this.now);
    });
  }

  /** Expiration only hides the card. The backend already marked it shown. */
  refresh() {
    this.now = Date.now();
    if (this.active.some(r => r.expiresAt <= this.now)) {
      this.active = this.active.filter(r => r.expiresAt > this.now);
    }
  }

  private drop(eventId: number) {
    this.active = this.active.filter(r => r.event_id !== eventId);
  }

  async snooze(r: ReminderNotice, minutes: number) {
    this.drop(r.event_id);
    try {
      await api.snoozeReminder(r.event_id, minutes);
    } catch (e) {
      this.error = `Couldn't snooze "${r.title}": ${errorMessage(e)}`;
    }
  }

  async dismiss(r: ReminderNotice) {
    this.drop(r.event_id);
    try {
      await api.dismissReminder(r.event_id);
    } catch (e) {
      this.error = `Couldn't dismiss "${r.title}": ${errorMessage(e)}`;
    }
  }

  async dismissAll() {
    for (const r of [...this.active]) await this.dismiss(r);
  }
}

export const reminderStore = new ReminderStore();

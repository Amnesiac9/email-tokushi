// Reminders that came due: shown in the corner until snoozed or dismissed.

import { api, errorMessage, type ReminderNotice } from '$lib/api';

class ReminderStore {
  active = $state<ReminderNotice[]>([]);
  error = $state<string | null>(null);
  private started = false;

  /** Follow reminders from the backend.  Once, at startup. */
  async init() {
    if (this.started) return;
    this.started = true;
    await api.onEvent(event => {
      if (event.type !== 'reminders') return;
      const fresh = event.reminders.filter(r => !this.active.some(a => a.event_id === r.event_id));
      this.active = [...this.active, ...fresh];
    });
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

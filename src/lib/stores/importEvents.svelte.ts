// Importing a calendar file (.ics), from this computer or attached to an
// email, into a calendar chosen in the dialog.  Nobody is invited.

import { api, errorMessage, type Calendar, type EventInput, type ImportResult, type MessageAttachment } from '$lib/api';
import { localZone } from '$lib/calendar/zones';
import { calendarKey, calendarStore } from '$lib/stores/calendar.svelte';
import { eventEditor } from '$lib/stores/eventEditor.svelte';
import { uiStore } from '$lib/stores/ui.svelte';

export interface ImportState {
  /** The file's name. */
  name:     string;
  /** The events in it (`null` while it's read). */
  events:   EventInput[] | null;
  /** The calendar to add them to (`account/calendar`). */
  calendar: string;
  busy:     boolean;
  error:    string | null;
  result:   ImportResult | null;
}

/** A file's name says it's a calendar file. */
export function isCalendarFile(f: { name: string; content_type: string }): boolean {
  const name = f.name.toLowerCase();
  const type = f.content_type.toLowerCase();
  return name.endsWith('.ics') || name.endsWith('.ical') || type.startsWith('text/calendar') || type.startsWith('application/ics');
}

class ImportStore {
  state = $state<ImportState | null>(null);

  /** The dialog, reading a file.  `calendar`, else `accountId`'s main one, else the usual. */
  private open(name: string, calendar?: Calendar, accountId?: string): ImportState {
    const writable = eventEditor.writable();
    const target = calendar
      ?? writable.find(c => c.is_default && c.account_id === accountId)
      ?? eventEditor.defaultCalendar();
    this.state = { name, events: null, calendar: target ? calendarKey(target) : '', busy: false, error: null, result: null };
    return this.state;
  }

  private async read(state: ImportState, events: Promise<EventInput[]>) {
    try {
      const found = await events;
      if (this.state === state) state.events = found;
    } catch (e) {
      if (this.state === state) state.error = errorMessage(e);
    }
  }

  /** A file chosen on this computer (into `calendar`, when it was picked for one). */
  async fromFile(file: File, calendar?: Calendar) {
    const state = this.open(file.name, calendar);
    await this.read(state, file.text().then(text => api.readCalendarFile(text)));
  }

  /** A file attached to an email (into the main calendar of the account it came to). */
  async fromAttachment(messageId: number, file: MessageAttachment, accountId: string) {
    const state = this.open(file.name, undefined, accountId);
    await this.read(state, api.readAttachmentCalendar(messageId, file.id));
  }

  async run() {
    const s = this.state;
    if (!s?.events?.length || s.busy || !s.calendar) return;
    const [accountId, ...rest] = s.calendar.split('/');
    s.busy = true;
    s.error = null;
    try {
      // Times without a zone (floating) are this computer's, also for a series after a clock change.
      const events = s.events.map(e => (e.all_day || e.time_zone ? e : { ...e, time_zone: localZone() }));
      const result = await api.importEvents(accountId, rest.join('/'), events);
      if (this.state !== s) return;
      s.result = result;
      calendarStore.setLastCalendar(s.calendar);
      await calendarStore.reload();
    } catch (e) {
      if (this.state === s) s.error = errorMessage(e);
    } finally {
      s.busy = false;
    }
  }

  /** One event: check it in the editor before adding it. */
  edit() {
    const s = this.state;
    const input = s?.events?.[0];
    if (!s || !input) return;
    this.state = null;
    eventEditor.openWith(input, { calendar: s.calendar, returnTo: uiStore.mode === 'mail' ? 'mail' : undefined });
  }

  /** After importing: the calendar, at the first event. */
  show() {
    const first = this.state?.events?.[0];
    this.state = null;
    if (!first) return;
    uiStore.setMode('calendar');
    calendarStore.opened();
    const [y, m, d] = first.start.slice(0, 10).split('-').map(Number);
    calendarStore.goTo(first.all_day ? new Date(y, m - 1, d) : new Date(first.start));
  }

  close() {
    this.state = null;
  }
}

export const importStore = new ImportStore();

// Creating and editing events: the quick-create card, the full form, and
// the questions asked before changing a series or cancelling a meeting.

import {
  api, errorMessage,
  type Calendar, type CalendarEvent, type EditScope, type EventInput, type Invitee, type MessageSummary, type Recurrence,
  type RsvpInput, type Sensitivity, type ShowAs,
} from '$lib/api';
import { parseAddresses } from '$lib/addresses';
import { addDays, dayKey, eventEnd, eventStart } from '$lib/calendar/dates';
import { eventTitle } from '$lib/calendar/eventStyle';
import { localZone, wallTime, zoneList, zonedInstant } from '$lib/calendar/zones';
import { accountStore } from '$lib/stores/accounts.svelte';
import { calendarKey, calendarStore } from '$lib/stores/calendar.svelte';
import { meetingSuggestions } from '$lib/stores/meetingSuggestions.svelte';
import { messageStore } from '$lib/stores/messages.svelte';
import { settingsStore } from '$lib/stores/settings.svelte';
import { uiStore, type AppMode } from '$lib/stores/ui.svelte';
import { undoStore } from '$lib/stores/undo.svelte';
import { SvelteMap } from 'svelte/reactivity';

/** The form's fields.  Dates and times are wall-clock in `timeZone`. */
export interface EventDraft {
  accountId:   string;
  calendarId:  string;
  title:       string;
  location:    string;
  allDay:      boolean;
  startDate:   string;
  startTime:   string;
  /** All-day: the last day (inclusive). */
  endDate:     string;
  endTime:     string;
  timeZone:    string;
  showAs:      ShowAs;
  sensitivity: Sensitivity;
  categories:  string[];
  reminder:    number | null;
  /** The description as shown; `bodyChanged` once edited. */
  bodyHtml:    string;
  bodyChanged: boolean;
  recurrence:  Recurrence | null;
  recurrenceChanged: boolean;
  /** People invited (a meeting). */
  attendees:   Invitee[];
  attendeesChanged: boolean;
  /** A Teams meeting. */
  online:      boolean;
  onlineChanged: boolean;
}

export interface EditorForm {
  draft:   EventDraft;
  /** The event being changed (`null`: a new one). */
  event:   CalendarEvent | null;
  scope:   EditScope;
  /** The description and pattern are still loading. */
  loading: boolean;
  /** A meeting you were invited to: only your reminder, show as and categories change. */
  invited: boolean;
  saving:  boolean;
  error:   string | null;
  /** Opened from the mail view (Add to calendar): it's shown again when the form closes. */
  returnTo?: AppMode;
  /** The email it's made from: saved, that email's suggested time is settled. */
  messageId?: number;
}

export interface QuickCreate {
  draft:  EventDraft;
  /** Where the click was (the card opens beside it). */
  x:      number;
  y:      number;
  saving: boolean;
  error:  string | null;
}

/** A question before acting on an occurrence or a meeting. */
export interface Ask {
  kind:  'edit' | 'delete';
  event: CalendarEvent;
}

/** Answering an invitation with more than one click (a note, a new time, the series). */
export interface Answer {
  event:   CalendarEvent;
  rsvp:    RsvpInput;
  /** An invitation not in your calendar yet: the email it came in. */
  messageId: number | null;
  /** The whole series (an occurrence of one). */
  series:  boolean;
  propose: boolean;
  saving:  boolean;
  error:   string | null;
}

/** A meeting dragged to another time: shown there, and saved once you agree to tell the attendees. */
export interface Move {
  /** As it was. */
  event: CalendarEvent;
  moved: CalendarEvent;
  input: EventInput;
}

export const DEFAULT_REMINDER = 15;
/** How long a new event is. */
export const DEFAULT_MINUTES = 30;

function parseDay(key: string): Date {
  const [y, m, d] = key.split('-').map(Number);
  return new Date(y, m - 1, d);
}

/** A zone the pickers know (the event's may be one the browser lacks). */
function knownZone(zone: string | null | undefined): string {
  return zone && zoneList().includes(zone) ? zone : localZone();
}

/** A Teams meeting's join link (others, such as Zoom's, don't tick "Teams meeting"). */
function isTeamsLink(url: string | null): boolean {
  if (!url) return false;
  try {
    const host = new URL(url).hostname.toLowerCase();
    return ['teams.microsoft.com', 'teams.live.com'].some(h => host === h || host.endsWith(`.${h}`));
  } catch {
    return false;
  }
}

/** Start and end as instants (all-day: local midnights), for checks and the card. */
export function draftRange(d: EventDraft): { start: Date; end: Date } {
  if (d.allDay) return { start: parseDay(d.startDate), end: addDays(parseDay(d.endDate), 1) };
  return { start: zonedInstant(d.startDate, d.startTime, d.timeZone), end: zonedInstant(d.endDate, d.endTime, d.timeZone) };
}

/** What the backend takes.  `isNew`: a new event (description and pattern always sent). */
export function draftToInput(d: EventDraft, isNew: boolean): EventInput {
  const { start, end } = draftRange(d);
  return {
    calendar_id:      d.calendarId,
    title:            d.title.trim(),
    location:         d.location.trim(),
    start:            d.allDay ? d.startDate : start.toISOString(),
    end:              d.allDay ? dayKey(end) : end.toISOString(),
    all_day:          d.allDay,
    time_zone:        d.timeZone,
    show_as:          d.showAs,
    sensitivity:      d.sensitivity,
    categories:       [...d.categories],
    reminder_minutes: d.reminder,
    body_html:        isNew || d.bodyChanged ? d.bodyHtml : null,
    recurrence:       isNew || d.recurrenceChanged ? d.recurrence : null,
    attendees:        isNew || d.attendeesChanged ? d.attendees.map(a => ({ ...a })) : null,
    online_meeting:   isNew ? (d.online || null) : d.onlineChanged ? d.online : null,
  };
}

/** A cached event as input (to put a deleted one back). */
function inputFromEvent(e: CalendarEvent, bodyHtml: string | null): EventInput {
  return {
    calendar_id:      e.calendar_id,
    title:            e.title,
    location:         e.location,
    start:            e.all_day ? e.start.slice(0, 10) : e.start,
    end:              e.all_day ? e.end.slice(0, 10) : e.end,
    all_day:          e.all_day,
    time_zone:        e.time_zone,
    show_as:          e.show_as,
    sensitivity:      e.sensitivity,
    categories:       [...e.categories],
    reminder_minutes: e.reminder_minutes,
    body_html:        bodyHtml,
    recurrence:       null,
    attendees:        null,
    online_meeting:   null,
  };
}

class EventEditorStore {
  form  = $state<EditorForm | null>(null);
  quick = $state<QuickCreate | null>(null);
  ask   = $state<Ask | null>(null);
  /** An action failed outside the form (delete, undo). */
  error = $state<string | null>(null);

  /** Calendars new events can go in, in account order. */
  writable(): Calendar[] {
    return calendarStore.calendars.filter(c => c.can_edit);
  }

  /** Where new events go: the last one used, else the default account's main calendar. */
  defaultCalendar(): Calendar | undefined {
    const writable = this.writable();
    const last = calendarStore.lastCalendar;
    return (
      writable.find(c => calendarKey(c) === last) ??
      writable.find(c => c.is_default && c.account_id === settingsStore.defaultAccountId) ??
      writable.find(c => c.is_default) ??
      writable[0]
    );
  }

  private newDraft(start: Date, end: Date, allDay: boolean, calendar = this.defaultCalendar()): EventDraft | null {
    if (!calendar) {
      this.error = 'None of your accounts has a calendar Tokushi can add events to.';
      return null;
    }
    const zone = localZone();
    const s = wallTime(start, zone);
    const e = wallTime(end, zone);
    return {
      accountId:   calendar.account_id,
      calendarId:  calendar.id,
      title:       '',
      location:    '',
      allDay,
      startDate:   allDay ? dayKey(start) : s.date,
      startTime:   s.time,
      endDate:     allDay ? dayKey(addDays(end, -1)) : e.date,
      endTime:     e.time,
      timeZone:    zone,
      showAs:      allDay ? 'free' : 'busy',
      sensitivity: 'normal',
      categories:  [],
      reminder:    allDay ? null : DEFAULT_REMINDER,
      bodyHtml:    '',
      bodyChanged: false,
      recurrence:  null,
      recurrenceChanged: false,
      attendees:   [],
      attendeesChanged: false,
      online:      false,
      onlineChanged: false,
    };
  }

  /** The next half hour from now, for 30 minutes (or the given day at 9:00). */
  private defaultTimes(day?: Date): { start: Date; end: Date } {
    let start: Date;
    if (day) {
      start = new Date(day.getFullYear(), day.getMonth(), day.getDate(), 9, 0);
    } else {
      start = new Date();
      start.setSeconds(0, 0);
      start.setMinutes(start.getMinutes() < 30 ? 30 : 60);
    }
    return { start, end: new Date(start.getTime() + DEFAULT_MINUTES * 60_000) };
  }

  /** The full form for a new event (New event button, More options). */
  openNew(start?: Date, end?: Date, allDay = false) {
    const times = start && end ? { start, end } : this.defaultTimes(calendarStore.anchor > new Date() ? calendarStore.anchor : undefined);
    const draft = this.newDraft(times.start, times.end, allDay);
    if (!draft) return;
    this.quick = null;
    calendarStore.closePeek();
    this.form = { draft, event: null, scope: 'occurrence', loading: false, invited: false, saving: false, error: null };
  }

  /** The full form filled in from an email or a calendar file (without a
   *  start, the next half hour).  The calendar: `calendar` (a key), else
   *  `accountId`'s main one (the account the email came to), else the usual.
   *  `returnTo`: the view to show again once the form closes; `messageId`:
   *  the email it's from; `attendees`: people to invite. */
  openWith(
    input: EventInput,
    opts: { calendar?: string; accountId?: string; returnTo?: AppMode; messageId?: number; attendees?: Invitee[] } = {},
  ) {
    const { returnTo, messageId } = opts;
    const writable = this.writable();
    const calendar = writable.find(c => calendarKey(c) === opts.calendar)
      ?? writable.find(c => c.is_default && c.account_id === opts.accountId)
      ?? this.defaultCalendar();
    const zone = knownZone(input.time_zone);
    const timed = input.start && input.end ? { start: new Date(input.start), end: new Date(input.end) } : this.defaultTimes();
    const draft = this.newDraft(timed.start, timed.end, false, calendar);
    if (!draft) {
      // Shown where you are.
      if (returnTo === 'mail') {
        messageStore.actionError = this.error;
        this.error = null;
      }
      return;
    }
    Object.assign(draft, {
      title:       input.title,
      location:    input.location,
      showAs:      input.show_as === 'unknown' ? 'busy' : input.show_as,
      sensitivity: input.sensitivity,
      reminder:    input.reminder_minutes ?? DEFAULT_REMINDER,
      bodyHtml:    input.body_html ?? '',
      recurrence:  input.recurrence,
      attendees:   opts.attendees ?? [],
    });
    if (input.all_day && input.start && input.end) {
      // Floating dates; the end is exclusive.
      draft.allDay = true;
      draft.startDate = input.start;
      draft.endDate = dayKey(addDays(parseDay(input.end), -1));
      if (draft.endDate < draft.startDate) draft.endDate = draft.startDate;
      draft.showAs = input.show_as === 'busy' ? 'free' : draft.showAs;
      draft.reminder = input.reminder_minutes;
    } else if (input.start && input.end) {
      const s = wallTime(timed.start, zone);
      const e = wallTime(timed.end, zone);
      Object.assign(draft, { startDate: s.date, startTime: s.time, endDate: e.date, endTime: e.time, timeZone: zone });
    }
    this.quick = null;
    calendarStore.closePeek();
    uiStore.setMode('calendar');
    calendarStore.opened();
    calendarStore.goTo(draftRange(draft).start);
    this.form = { draft, event: null, scope: 'occurrence', loading: false, invited: false, saving: false, error: null, returnTo, messageId };
  }

  /** Add to calendar: a new event from an email (its calendar file, the
   *  meeting its text describes or suggests, else its subject and text).
   *  `invite`: a meeting with whoever sent it (a time they suggested), or
   *  the people you sent it to. */
  async addFromMessage(m: MessageSummary, invite = false) {
    const own = new Set(accountStore.accounts.map(a => a.email.toLowerCase()));
    const mine = own.has(m.from_address.trim().toLowerCase());
    const people = mine ? parseAddresses(m.to_addresses) : [{ name: m.from_name, address: m.from_address.trim() }];
    const attendees = (invite ? people : [])
      .filter(p => p.address && !own.has(p.address.toLowerCase()))
      .map((p): Invitee => ({ ...p, kind: 'required' }));
    try {
      const input = await api.eventFromMessage(m.id);
      this.openWith(input, { accountId: m.account_id, returnTo: uiStore.mode === 'mail' ? 'mail' : undefined, messageId: m.id, attendees });
    } catch (e) {
      messageStore.actionError = `Couldn't make an event from this email: ${errorMessage(e)}`;
    }
  }

  /** The quick card for a slot clicked in the grid (or a day in Month). */
  openQuick(start: Date, end: Date, allDay: boolean, x: number, y: number) {
    const draft = this.newDraft(start, end, allDay);
    if (!draft) return;
    calendarStore.closePeek();
    this.quick = { draft, x, y, saving: false, error: null };
  }

  /** Quick card → full form, keeping what was typed. */
  expandQuick() {
    if (!this.quick) return;
    this.form = { draft: this.quick.draft, event: null, scope: 'occurrence', loading: false, invited: false, saving: false, error: null };
    this.quick = null;
  }

  /** Whether the event is in a calendar you can change. */
  canEdit(e: CalendarEvent): boolean {
    return !!calendarStore.calendarOf(e)?.can_edit;
  }

  /** A meeting someone else organises (you answer it; you can't move it). */
  isInvite(e: CalendarEvent): boolean {
    return !e.is_organizer && e.attendees.length > 0;
  }

  /** Whether dragging may change its time (not an invitation). */
  canMove(e: CalendarEvent): boolean {
    return this.canEdit(e) && !this.isInvite(e);
  }

  /** Edit: asks first for an occurrence of a series. */
  requestEdit(e: CalendarEvent) {
    calendarStore.closePeek();
    if (e.series_id && e.kind !== 'series_master') this.ask = { kind: 'edit', event: e };
    else this.edit(e, 'occurrence');
  }

  /** Delete: asks first for an occurrence, or a meeting with attendees (a cancellation, with a note). */
  requestDelete(e: CalendarEvent) {
    calendarStore.closePeek();
    if ((e.series_id && e.kind !== 'series_master') || e.attendees.length > 0) this.ask = { kind: 'delete', event: e };
    else this.remove(e, 'occurrence');
  }

  // ── Answering invitations ─────────────────────────────────────────────────

  answer = $state<Answer | null>(null);
  /** Emailed invitations answered here (by message id), until they're in the calendar. */
  answered = new SvelteMap<number, RsvpInput['response']>();

  /** Answer at once (the organizer is told), this occurrence.  `messageId`:
   *  an invitation not in your calendar yet, from that email. */
  async respond(e: CalendarEvent, response: RsvpInput['response'], messageId: number | null = null) {
    await this.sendAnswer(e, { response, comment: '', send: true, proposed_start: null, proposed_end: null }, 'occurrence', undefined, messageId);
  }

  /** The answer dialog: a note, not telling the organizer, another time, the series. */
  openAnswer(e: CalendarEvent, response: RsvpInput['response'], propose = false, messageId: number | null = null) {
    calendarStore.closePeek();
    this.answer = {
      event: e,
      messageId,
      rsvp: {
        response, comment: '', send: true,
        proposed_start: propose ? e.start : null,
        proposed_end: propose ? e.end : null,
      },
      series: false,
      propose,
      saving: false,
      error: null,
    };
  }

  async submitAnswer() {
    const a = this.answer;
    if (!a || a.saving) return;
    a.saving = true;
    a.error = null;
    const rsvp: RsvpInput = a.propose ? { ...a.rsvp } : { ...a.rsvp, proposed_start: null, proposed_end: null };
    const ok = await this.sendAnswer(a.event, rsvp, a.series ? 'series' : 'occurrence', a, a.messageId);
    if (ok) this.answer = null;
    else if (this.answer) this.answer.saving = false;
  }

  private async sendAnswer(
    e: CalendarEvent, rsvp: RsvpInput, scope: EditScope, dialog?: Answer, messageId: number | null = null,
  ): Promise<boolean> {
    calendarStore.closePeek();
    try {
      if (messageId !== null) {
        await api.respondToInvite(messageId, rsvp);
        this.answered.set(messageId, rsvp.response);
      } else {
        await api.respondToEvent(e.id, rsvp, scope);
      }
      await calendarStore.reload();
      return true;
    } catch (err) {
      const message = `Couldn't answer "${eventTitle(e)}": ${errorMessage(err)}`;
      if (dialog) dialog.error = message;
      else this.error = message;
      return false;
    }
  }

  async edit(e: CalendarEvent, scope: EditScope) {
    this.ask = null;
    this.quick = null;
    const zone = knownZone(e.time_zone);
    const start = eventStart(e);
    const end = eventEnd(e);
    const s = wallTime(new Date(e.start), zone);
    const en = wallTime(new Date(e.end), zone);
    const draft: EventDraft = {
      accountId:   e.account_id,
      calendarId:  e.calendar_id,
      title:       e.title,
      location:    e.location,
      allDay:      e.all_day,
      startDate:   e.all_day ? dayKey(start) : s.date,
      // All-day: the times to use if All day is turned off.
      startTime:   e.all_day ? '09:00' : s.time,
      endDate:     e.all_day ? dayKey(addDays(end, -1)) : en.date,
      endTime:     e.all_day ? '09:30' : en.time,
      timeZone:    zone,
      showAs:      e.show_as === 'unknown' ? 'busy' : e.show_as,
      sensitivity: e.sensitivity,
      categories:  [...e.categories],
      reminder:    e.reminder_minutes,
      bodyHtml:    '',
      bodyChanged: false,
      recurrence:  null,
      recurrenceChanged: false,
      attendees:   e.attendees.map(a => ({ name: a.name, address: a.address, kind: a.kind })),
      attendeesChanged: false,
      online:      isTeamsLink(e.online_url),
      onlineChanged: false,
    };
    const form: EditorForm = { draft, event: e, scope, loading: true, invited: this.isInvite(e), saving: false, error: null };
    this.form = form;
    try {
      const details = await api.getEventDetails(e.id);
      if (this.form?.event?.id !== e.id) return;
      this.form.draft.bodyHtml = details.body_html;
      this.form.draft.recurrence = details.recurrence;
    } catch (err) {
      if (this.form?.event?.id === e.id) this.form.error = `Couldn't load the description: ${errorMessage(err)}`;
    } finally {
      if (this.form?.event?.id === e.id) this.form.loading = false;
    }
  }

  close() {
    const back = this.form?.returnTo;
    this.form = null;
    this.confirming = false;
    if (back) uiStore.setMode(back);
  }

  closeQuick() {
    this.quick = null;
  }

  /** Asking before the form's save emails its attendees. */
  confirming = $state(false);

  /** Who saving the form emails (not yourself): the people invited, and the
   *  ones taken off.  Nobody for a meeting someone else organises. */
  get recipients(): { invited: Invitee[]; removed: Invitee[] } {
    const form = this.form;
    if (!form || form.invited) return { invited: [], removed: [] };
    const { attendees, accountId } = form.draft;
    const kept = new Set(attendees.map(a => a.address.trim().toLowerCase()));
    return {
      invited: this.others(attendees, accountId),
      removed: this.others(form.event?.attendees ?? [], accountId).filter(a => !kept.has(a.address.trim().toLowerCase())),
    };
  }

  /** The people in `list` who aren't you. */
  others(list: Invitee[], accountId: string): Invitee[] {
    const me = accountStore.accounts.find(a => a.id === accountId)?.email.toLowerCase();
    return list.filter(a => a.address.trim().toLowerCase() !== me);
  }

  /** Whether saving the form emails anyone (its button says Send). */
  get sends(): boolean {
    const { invited, removed } = this.recipients;
    return invited.length > 0 || removed.length > 0;
  }

  /** The form's Save / Send: asks first when it emails people. */
  submit() {
    const form = this.form;
    if (!form || form.saving || form.loading) return;
    const { start, end } = draftRange(form.draft);
    if (this.sends && end >= start) this.confirming = true;
    else this.save('form');
  }

  /** Save the form or the quick card. */
  async save(which: 'form' | 'quick') {
    const state = which === 'form' ? this.form : this.quick;
    if (!state || state.saving) return;
    const draft = state.draft;
    const { start, end } = draftRange(draft);
    if (end < start) {
      state.error = 'The event ends before it starts.';
      return;
    }
    const event = which === 'form' ? this.form!.event : null;
    state.saving = true;
    state.error = null;
    try {
      if (event) await api.updateEvent(event.id, draftToInput(draft, false), this.form!.scope);
      else await api.createEvent(draft.accountId, draftToInput(draft, true));
      calendarStore.setLastCalendar(`${draft.accountId}/${draft.calendarId}`);
      const from = which === 'form' ? this.form?.messageId : undefined;
      if (from !== undefined) meetingSuggestions.settle(from);
      if (which === 'form') this.close();
      else this.quick = null;
      await calendarStore.reload();
    } catch (e) {
      state.error = errorMessage(e);
    } finally {
      state.saving = false;
    }
  }

  /** Move an event by whole days (Month view, the all-day strip). */
  moveByDays(e: CalendarEvent, days: number) {
    if (days === 0) return;
    this.moveEvent(e, addDays(eventStart(e), days), addDays(eventEnd(e), days));
  }

  /** Asking before a dragged meeting's new time goes to its attendees. */
  moving = $state<Move | null>(null);

  /** A dragged event: new times, shown at once, then saved (that occurrence
   *  only).  A meeting with other people asks first. */
  async moveEvent(e: CalendarEvent, start: Date, end: Date) {
    const input = inputFromEvent(e, null);
    if (e.all_day) {
      // Floating dates: the local days the event now covers.
      input.start = dayKey(start);
      input.end = dayKey(end);
    } else {
      input.start = start.toISOString();
      input.end = end.toISOString();
    }
    const times = e.all_day ? { start: `${input.start}T00:00:00Z`, end: `${input.end}T00:00:00Z` } : { start: input.start, end: input.end };
    calendarStore.patchEvent(e.id, times);
    if (this.others(e.attendees, e.account_id).length > 0) this.moving = { event: e, moved: { ...e, ...times }, input };
    else await this.saveMove(e, input);
  }

  /** Send the dragged meeting's new time. */
  async confirmMove() {
    const move = this.moving;
    if (!move) return;
    this.moving = null;
    // A sync may have put the old time back while you were asked.
    calendarStore.patchEvent(move.event.id, { start: move.moved.start, end: move.moved.end });
    await this.saveMove(move.event, move.input);
  }

  /** Put the dragged meeting back where it was. */
  cancelMove() {
    const move = this.moving;
    this.moving = null;
    if (move) calendarStore.patchEvent(move.event.id, { start: move.event.start, end: move.event.end });
  }

  private async saveMove(e: CalendarEvent, input: EventInput) {
    try {
      await api.updateEvent(e.id, input, 'occurrence');
    } catch (err) {
      this.error = `Couldn't move "${eventTitle(e)}": ${errorMessage(err)}`;
    }
    await calendarStore.reload();
  }

  /** Delete; a single event (not a meeting) can be put back with Undo.  `comment`: a cancelled meeting's note. */
  async remove(e: CalendarEvent, scope: EditScope, comment: string | null = null) {
    this.ask = null;
    this.error = null;
    if (this.form?.event?.id === e.id) this.form = null;
    const undoable = scope === 'occurrence' && e.kind === 'single' && e.attendees.length === 0;
    let restore: EventInput | null = null;
    try {
      if (undoable) {
        const details = await api.getEventDetails(e.id).catch(() => null);
        restore = inputFromEvent(e, details?.body_html ?? null);
      }
      await api.deleteEvent(e.id, scope, comment);
      await calendarStore.reload();
    } catch (err) {
      this.error = `Couldn't delete "${eventTitle(e)}": ${errorMessage(err)}`;
      return;
    }
    if (restore) {
      const input = restore;
      undoStore.push({
        label: `Deleted "${eventTitle(e)}"`,
        run: async () => {
          await api.createEvent(e.account_id, input);
          await calendarStore.reload();
        },
      });
    }
  }
}

export const eventEditor = new EventEditorStore();

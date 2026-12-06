// The calendar: which calendars show (and in what colour), the view and
// date, and the cached events for the days on screen.

import { SvelteSet } from 'svelte/reactivity';
import { api, type Calendar, type CalendarEvent, type CalendarStatus } from '$lib/api';
import { addDays, startOfDay, stepAnchor, viewDays, type CalendarView } from '$lib/calendar/dates';
import { readPref, writePref } from '$lib/stores/persist';
import { NO_FILTER, filterActive as filtering, matchesFilter, type EventFilter } from '$lib/calendar/filter';

export const PREF_CALENDAR = 'calendar_prefs';

interface CalendarPrefs {
  view?:   CalendarView;
  /** Hidden calendars (`calendarKey`). */
  hidden?: string[];
  /** Colours chosen in Tokushi (`calendarKey` → `#rrggbb`). */
  colors?: Record<string, string>;
  /** Where the last new event went (`calendarKey`). */
  lastCalendar?: string;
  /** Accounts whose calendar list is folded away. */
  collapsed?: string[];
}

/** Colours for calendars the server gives none (readable in light and dark). */
export const CALENDAR_COLORS = ['#4f8fd8', '#36a39d', '#d6679c', '#e8844a', '#8b6fd1', '#55a35a', '#d4a72c', '#d4524e'];

/** Least time between syncs started by opening the calendar. */
const SYNC_ON_OPEN_AFTER_MS = 60_000;

export function calendarKey(c: Calendar): string {
  return `${c.account_id}/${c.id}`;
}

/** The key of the calendar an event is in. */
export function eventCalendarKey(e: CalendarEvent): string {
  return `${e.account_id}/${e.calendar_id}`;
}

const keyOf = (c: Calendar | CalendarEvent) => ('calendar_id' in c ? eventCalendarKey(c) : calendarKey(c));

/** The new / rename / delete calendar dialog. */
export interface CalendarDialogState {
  kind:      'new' | 'rename' | 'delete';
  accountId: string;
  calendar?: Calendar;
}

export interface Peek {
  event: CalendarEvent;
  /** Where the clicked event is on screen. */
  rect:  DOMRect;
}

class CalendarStore {
  view      = $state<CalendarView>('week');
  /** The date the view is built around (local midnight). */
  anchor    = $state(startOfDay(new Date()));
  calendars = $state<Calendar[]>([]);
  /** Events in the loaded range, every calendar (hidden ones too). */
  events    = $state<CalendarEvent[]>([]);
  statuses  = $state<Record<string, CalendarStatus>>({});
  hidden    = new SvelteSet<string>();
  /** Accounts whose calendar list is folded away in the sidebar. */
  collapsed = new SvelteSet<string>();
  colors    = $state<Record<string, string>>({});
  peek      = $state<Peek | null>(null);
  dialog    = $state<CalendarDialogState | null>(null);
  sidebarCollapsed = $state(false);
  lastCalendar = $state<string | null>(null);

  /** The days on screen. */
  days = $derived(viewDays(this.view, this.anchor));

  /** What the header's filter lets through (for this session). */
  filter = $state<EventFilter>(NO_FILTER);
  filterActive = $derived(filtering(this.filter));

  visibleEvents = $derived(this.events.filter(e => !this.hidden.has(eventCalendarKey(e)) && matchesFilter(e, this.filter)));

  /** Categories to filter by: those of the shown calendars' loaded events, and any already checked. */
  categoriesInView = $derived(
    [...new Set([
      ...this.events.filter(e => !this.hidden.has(eventCalendarKey(e))).flatMap(e => e.categories),
      ...this.filter.categories,
    ])].sort((a, b) => a.localeCompare(b)),
  );

  // ── Search (the header's search box; results take the grid's place) ──────
  searchText    = $state('');
  /** The results show (closed when one is opened; the words stay in the box). */
  searchShown   = $state(false);
  searchResults = $state<CalendarEvent[]>([]);
  searchLoading = $state(false);
  private searchToken = 0;

  private hydrated = false;
  private initialized = false;
  /** Bumped per load, so a slow older load can't overwrite a newer one. */
  private loadToken = 0;
  private lastOpenSync = 0;

  /** Restore prefs.  Call once after `loadPersistedState()`. */
  hydrate() {
    const prefs = readPref<CalendarPrefs>(PREF_CALENDAR) ?? {};
    if (prefs.view) this.view = prefs.view;
    for (const key of prefs.hidden ?? []) this.hidden.add(key);
    this.colors = { ...(prefs.colors ?? {}) };
    this.lastCalendar = prefs.lastCalendar ?? null;
    for (const id of prefs.collapsed ?? []) this.collapsed.add(id);
    this.hydrated = true;
  }

  private save() {
    if (!this.hydrated) return;
    writePref(PREF_CALENDAR, {
      view: this.view, hidden: [...this.hidden], colors: this.colors, lastCalendar: this.lastCalendar ?? undefined,
      collapsed: [...this.collapsed],
    } satisfies CalendarPrefs);
  }

  toggleCollapsed(accountId: string) {
    if (this.collapsed.has(accountId)) this.collapsed.delete(accountId);
    else this.collapsed.add(accountId);
    this.save();
  }

  setLastCalendar(key: string) {
    if (this.lastCalendar === key) return;
    this.lastCalendar = key;
    this.save();
  }

  /** Load calendars and sync states, and follow changes.  Once, at startup. */
  async init() {
    if (this.initialized) return;
    this.initialized = true;
    let pending: ReturnType<typeof setTimeout> | null = null;
    await api.onEvent(event => {
      if (event.type === 'calendar_status') {
        this.statuses[event.status.account_id] = event.status;
      } else if (event.type === 'calendar_changed') {
        // Coalesce several accounts finishing together.
        if (pending) return;
        pending = setTimeout(() => {
          pending = null;
          this.reload();
        }, 200);
      }
    });
    await this.reload();
    try {
      for (const s of await api.getCalendarStatuses()) this.statuses[s.account_id] = s;
    } catch (e) {
      console.error('Failed to load calendar sync states:', e);
    }
  }

  /** Re-read calendars and the visible events from the cache. */
  async reload() {
    try {
      this.calendars = await api.listCalendars();
    } catch (e) {
      console.error('Failed to load calendars:', e);
    }
    await this.loadEvents();
  }

  async loadEvents() {
    const token = ++this.loadToken;
    const days = this.days;
    // A day either side: all-day events are floating dates, and the UTC
    // range of a local day differs from the floating one.
    const from = addDays(days[0], -1);
    const to = addDays(days[days.length - 1], 2);
    try {
      const events = await api.listCalendarEvents(from.toISOString(), to.toISOString());
      if (token === this.loadToken) this.events = events;
    } catch (e) {
      console.error('Failed to load events:', e);
    }
  }

  /** The Calendar view was opened: sync if it's been a minute. */
  opened() {
    this.loadEvents();
    if (Date.now() - this.lastOpenSync < SYNC_ON_OPEN_AFTER_MS) return;
    this.lastOpenSync = Date.now();
    api.syncCalendars(null).catch(e => console.error('Failed to start calendar sync:', e));
  }

  syncNow() {
    this.lastOpenSync = Date.now();
    api.syncCalendars(null).catch(e => console.error('Failed to start calendar sync:', e));
  }

  isSyncing(accountId?: string): boolean {
    return Object.values(this.statuses).some(s => s.syncing && (!accountId || s.account_id === accountId));
  }

  // ── Navigation ────────────────────────────────────────────────────────────

  setView(view: CalendarView) {
    if (this.view === view) return;
    this.view = view;
    this.peek = null;
    this.save();
    this.loadEvents();
  }

  goTo(date: Date, view?: CalendarView) {
    this.anchor = startOfDay(date);
    this.peek = null;
    if (view && view !== this.view) {
      this.view = view;
      this.save();
    }
    this.loadEvents();
  }

  step(by: 1 | -1) {
    this.goTo(stepAnchor(this.view, this.anchor, by));
  }

  today() {
    this.goTo(new Date());
  }

  // ── Calendars ─────────────────────────────────────────────────────────────

  calendarOf(e: CalendarEvent): Calendar | undefined {
    return this.calendars.find(c => c.account_id === e.account_id && c.id === e.calendar_id);
  }

  /** A calendar's colour: chosen in Tokushi, else the server's, else one from the palette. */
  colorOf(c: Calendar | CalendarEvent): string {
    const key = keyOf(c);
    if (this.colors[key]) return this.colors[key];
    const calendar = this.calendars.find(x => calendarKey(x) === key);
    if (calendar?.color) return calendar.color;
    const uncoloured = this.calendars.filter(x => !x.color && !this.colors[calendarKey(x)]);
    const i = Math.max(0, uncoloured.findIndex(x => calendarKey(x) === key));
    return CALENDAR_COLORS[i % CALENDAR_COLORS.length];
  }

  setColor(c: Calendar, color: string | null) {
    const key = calendarKey(c);
    const next = { ...this.colors };
    if (color) next[key] = color;
    else delete next[key];
    this.colors = next;
    this.save();
  }

  isShown(c: Calendar): boolean {
    return !this.hidden.has(calendarKey(c));
  }

  toggle(c: Calendar) {
    const key = calendarKey(c);
    if (this.hidden.has(key)) this.hidden.delete(key);
    else this.hidden.add(key);
    if (this.peek && eventCalendarKey(this.peek.event) === key) this.peek = null;
    this.save();
  }

  showOnly(c: Calendar) {
    this.hidden.clear();
    for (const other of this.calendars) if (calendarKey(other) !== calendarKey(c)) this.hidden.add(calendarKey(other));
    this.peek = null;
    this.save();
  }

  showAll() {
    this.hidden.clear();
    this.save();
  }

  /** Change a loaded event in place (a drag shows at once; the server catches up). */
  patchEvent(id: number, change: Partial<CalendarEvent>) {
    this.events = this.events.map(e => (e.id === id ? { ...e, ...change } : e));
  }

  // ── Filter ────────────────────────────────────────────────────────────────

  /** Check or uncheck one choice of a filter section. */
  toggleFilter<K extends keyof EventFilter>(section: K, value: EventFilter[K][number]) {
    const list = this.filter[section] as string[];
    const next = list.includes(value) ? list.filter(v => v !== value) : [...list, value];
    this.filter = { ...this.filter, [section]: next };
    if (this.peek && !matchesFilter(this.peek.event, this.filter)) this.peek = null;
  }

  clearFilter() {
    this.filter = NO_FILTER;
  }

  // ── Search ────────────────────────────────────────────────────────────────

  /** Events with these words in any calendar, nearest to now first. */
  async search(text: string) {
    this.searchText = text;
    const token = ++this.searchToken;
    const words = text.trim();
    if (!words) {
      this.searchShown = false;
      this.searchResults = [];
      this.searchLoading = false;
      return;
    }
    this.searchShown = true;
    this.searchLoading = true;
    try {
      const results = await api.searchEvents([], words, 100);
      if (token === this.searchToken) this.searchResults = results;
    } catch (e) {
      console.error('Event search failed:', e);
    } finally {
      if (token === this.searchToken) this.searchLoading = false;
    }
  }

  clearSearch() {
    this.search('');
  }

  // ── Peek ──────────────────────────────────────────────────────────────────

  openPeek(event: CalendarEvent, target: Element) {
    this.peek = { event, rect: target.getBoundingClientRect() };
  }

  closePeek() {
    this.peek = null;
  }
}

export const calendarStore = new CalendarStore();

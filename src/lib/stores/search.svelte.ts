// The search results' People and Events tabs, and recent searches (the
// Mail and Attachments tabs are message lists: `messageStore`).

import { api, type CalendarEvent, type PersonResult } from '$lib/api';
import { messageStore, type SearchScope } from '$lib/stores/messages.svelte';
import { PREF_RECENT_SEARCHES, readPref, writePref } from '$lib/stores/persist';

const RECENT_MAX = 8;

class SearchStore {
  people        = $state<PersonResult[]>([]);
  events        = $state<CalendarEvent[]>([]);
  loading       = $state(false);
  /** What the People / Events lists were loaded for. */
  private loadedFor = '';
  private recentList = $state<string[] | null>(null);
  /** A search asked for from elsewhere (the message list runs it). */
  request       = $state<string | null>(null);

  /** Search for `text` on the Mail tab (e.g. "from:addr" from the reading pane). */
  searchFor(text: string) {
    messageStore.searchTab = 'mail';
    this.request = text;
  }

  /** Searches run lately, newest first. */
  get recent(): string[] {
    // Read from the saved prefs until the first change (prefs load before the UI).
    return this.recentList ?? readPref<string[]>(PREF_RECENT_SEARCHES) ?? [];
  }

  remember(text: string) {
    const t = text.trim();
    if (!t) return;
    this.recentList = [t, ...this.recent.filter(r => r !== t)].slice(0, RECENT_MAX);
    writePref(PREF_RECENT_SEARCHES, this.recentList);
  }

  forget(text: string) {
    this.recentList = this.recent.filter(r => r !== text);
    writePref(PREF_RECENT_SEARCHES, this.recentList);
  }

  /** Load the People or Events tab for the open search (once per search). */
  async loadTab() {
    const tab = messageStore.searchTab;
    const text = messageStore.searchText.trim();
    if ((tab !== 'people' && tab !== 'events') || !text) return;
    const key = `${tab}\u0000${text}\u0000${JSON.stringify(messageStore.searchScope)}`;
    if (key === this.loadedFor) return;
    this.loadedFor = key;
    this.loading = true;
    try {
      if (tab === 'people') {
        const people = await api.searchPeople(text, 60);
        if (this.loadedFor === key) this.people = people;
      } else {
        const events = await api.searchEvents(eventAccounts(messageStore.searchScope), text, 60);
        if (this.loadedFor === key) this.events = events;
      }
    } catch (e) {
      console.error('Search failed:', e);
    } finally {
      if (this.loadedFor === key) this.loading = false;
    }
  }

  /** Forget loaded lists (the search changed or ended). */
  reset() {
    this.loadedFor = '';
    this.people = [];
    this.events = [];
  }
}

/** Calendars to search: every account's, or the scope's account. */
function eventAccounts(scope: SearchScope): string[] {
  return scope.kind === 'all' ? [] : [scope.accountId];
}

export const searchStore = new SearchStore();

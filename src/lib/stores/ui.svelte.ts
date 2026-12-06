import { SvelteSet } from 'svelte/reactivity';
import { PREF_LIST_PREFS, readPref, writePref } from '$lib/stores/persist';
import { settingsStore } from '$lib/stores/settings.svelte';

/** Group keys whose collapsed state is remembered (per account Pinned sections). */
const REMEMBERED_GROUP = 'pinned:';

interface ListPrefs {
  collapsedGroups: string[];
}

/** Default widths of the mail sidebar and message list (double-clicking their edge goes back to them). */
const SIDEBAR_WIDTH = 240;
const LIST_WIDTH = 320;

/** Mail or Calendar (the switcher in the sidebar header, Ctrl+1 / Ctrl+2). */
export type AppMode = 'mail' | 'calendar';

export type SettingsNav =
  | { type: 'general'; category: 'reading' | 'composing' | 'notifications' | 'appearance' | 'window' | 'accounts' | 'updates' }
  | { type: 'account'; accountId: string };

class UIStore {
  /**
   * Message-list groups the user collapsed (keys from `groupMessages`, and
   * `pinned:<account id>` / `pinned:unified`, which are remembered).
   */
  collapsedGroups = new SvelteSet<string>();

  private hydrated = false;

  /** Restore remembered groups.  Call once after `loadPersistedState()`. */
  hydrate() {
    this.hydrated = true;
    for (const key of readPref<ListPrefs>(PREF_LIST_PREFS)?.collapsedGroups ?? []) this.collapsedGroups.add(key);
  }

  toggleGroup(key: string) {
    if (this.collapsedGroups.has(key)) this.collapsedGroups.delete(key);
    else this.collapsedGroups.add(key);
    if (this.hydrated && key.startsWith(REMEMBERED_GROUP)) {
      const remembered = [...this.collapsedGroups].filter(k => k.startsWith(REMEMBERED_GROUP));
      writePref(PREF_LIST_PREFS, { collapsedGroups: remembered } satisfies ListPrefs);
    }
  }

  /** The mail sidebar starts as wide as the calendar's (CalendarPage, 240px). */
  sidebarWidth = $state(SIDEBAR_WIDTH);
  listWidth = $state(LIST_WIDTH);
  sidebarCollapsed = $state(false);
  listCollapsed = $state(false);

  mode = $state<AppMode>('mail');

  /** Reading pane set to Fill (Settings → Appearance): the list fills the window. */
  get listOnly(): boolean {
    return settingsStore.general.readingPane === 'fill';
  }

  /** With the reading pane set to Fill: a message is open over the list. */
  readingOpen = $state(false);

  /** The list's rows in display order (message ids), for previous / next. */
  listOrder = $state.raw<number[]>([]);

  /** The selected message is on screen (its row alone isn't: it isn't read yet). */
  get messageShown(): boolean {
    return !this.listOnly || this.readingOpen;
  }

  /** Open the message being selected over the list (reading pane: Fill). */
  openReading() {
    if (this.listOnly) this.readingOpen = true;
  }

  settingsOpen = $state(false);
  /** The Add account dialog is open. */
  addingAccount = $state(false);
  settingsNav  = $state<SettingsNav>({ type: 'general', category: 'reading' });

  resizeSidebar(delta: number) {
    this.sidebarWidth = Math.max(180, Math.min(300, this.sidebarWidth + delta));
  }

  resizeList(delta: number) {
    this.listWidth = Math.max(260, Math.min(480, this.listWidth + delta));
  }

  /** Double-clicking a pane's edge: its default width. */
  resetSidebar() {
    this.sidebarWidth = SIDEBAR_WIDTH;
  }

  resetList() {
    this.listWidth = LIST_WIDTH;
  }

  toggleSidebar() {
    this.sidebarCollapsed = !this.sidebarCollapsed;
  }

  toggleList() {
    this.listCollapsed = !this.listCollapsed;
  }

  setMode(mode: AppMode) {
    this.mode = mode;
  }

  openSettings(nav?: SettingsNav) {
    if (nav) this.settingsNav = nav;
    this.settingsOpen = true;
  }

  closeSettings() {
    this.settingsOpen = false;
  }

  openAddAccount() {
    this.addingAccount = true;
  }

  closeAddAccount() {
    this.addingAccount = false;
  }

  navigateSettings(nav: SettingsNav) {
    this.settingsNav = nav;
  }
}

export const uiStore = new UIStore();

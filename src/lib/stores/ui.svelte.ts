import { SvelteSet } from 'svelte/reactivity';

export type SettingsNav =
  | { type: 'general'; category: 'reading' | 'composing' | 'notifications' | 'appearance' | 'accounts' }
  | { type: 'account'; accountId: string };

class UIStore {
  /** Message-list groups the user collapsed (keys from `groupMessages`). */
  collapsedGroups = new SvelteSet<string>();

  sidebarWidth = $state(220);
  listWidth = $state(320);
  sidebarCollapsed = $state(false);
  listCollapsed = $state(false);

  settingsOpen = $state(false);
  settingsNav  = $state<SettingsNav>({ type: 'general', category: 'reading' });

  resizeSidebar(delta: number) {
    this.sidebarWidth = Math.max(180, Math.min(300, this.sidebarWidth + delta));
  }

  resizeList(delta: number) {
    this.listWidth = Math.max(260, Math.min(480, this.listWidth + delta));
  }

  toggleSidebar() {
    this.sidebarCollapsed = !this.sidebarCollapsed;
  }

  toggleList() {
    this.listCollapsed = !this.listCollapsed;
  }

  openSettings(nav?: SettingsNav) {
    if (nav) this.settingsNav = nav;
    this.settingsOpen = true;
  }

  closeSettings() {
    this.settingsOpen = false;
  }

  navigateSettings(nav: SettingsNav) {
    this.settingsNav = nav;
  }
}

export const uiStore = new UIStore();

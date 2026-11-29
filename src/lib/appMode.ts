// Mail or Calendar: the switcher in each sidebar's header, Ctrl+1 / Ctrl+2.

import type { IconName } from '$lib/components/ui/icons';
import { calendarStore } from '$lib/stores/calendar.svelte';
import { uiStore, type AppMode } from '$lib/stores/ui.svelte';

export const MODES: { mode: AppMode; label: string; title: string; icon: IconName; key: string }[] = [
  { mode: 'mail', label: 'Mail', title: 'Mailboxes', icon: 'mail', key: 'Ctrl+1' },
  { mode: 'calendar', label: 'Calendar', title: 'Calendar', icon: 'calendar', key: 'Ctrl+2' },
];

export function switchMode(mode: AppMode) {
  if (uiStore.mode === mode) return;
  uiStore.setMode(mode);
  if (mode === 'calendar') calendarStore.opened();
}

/** Ctrl+1 / Ctrl+2 (as in Outlook); true when handled. */
export function modeShortcut(e: KeyboardEvent): boolean {
  if (!(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey) return false;
  const i = ['1', '2'].indexOf(e.key);
  if (i === -1) return false;
  e.preventDefault();
  switchMode(MODES[i].mode);
  return true;
}

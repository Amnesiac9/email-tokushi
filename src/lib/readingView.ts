// With the reading pane set to Fill (Settings → Appearance), the list
// fills the window and a message opens over it, as in Outlook.

import { uiStore } from '$lib/stores/ui.svelte';
import { draftStore } from '$lib/stores/draft.svelte';
import { messageStore } from '$lib/stores/messages.svelte';

/** Back to the list; a draft being written waits as a tab. */
export function backToList() {
  if (!uiStore.listOnly) return;
  if (draftStore.composeOpen) draftStore.backgroundActive();
  uiStore.readingOpen = false;
}

/** The list row before (-1) or after (1) the open message, if any. */
export function adjacentRow(step: -1 | 1): number | null {
  const order = uiStore.listOrder;
  const id = messageStore.selectedId;
  if (id === null) return null;
  // A message opened from its conversation counts as the conversation's row.
  let at = order.indexOf(id);
  if (at === -1) {
    const members = messageStore.selectedMessage ? messageStore.threadOf(messageStore.selectedMessage) : undefined;
    at = order.findIndex(row => members?.some(m => m.id === row) || messageStore.rowOf(row)?.members.some(m => m.id === id));
  }
  if (at === -1) return null;
  return order[at + step] ?? null;
}

/** Open the previous or next message of the list. */
export function openAdjacent(step: -1 | 1) {
  const next = adjacentRow(step);
  if (next === null) return;
  if (draftStore.composeOpen) draftStore.backgroundActive();
  uiStore.openReading();
  messageStore.select(next);
}

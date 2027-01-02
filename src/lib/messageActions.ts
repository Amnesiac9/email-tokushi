// Actions on a message, shared by the reading pane's bar and the list's
// right-click menu.

import type { MessageSummary } from '$lib/api';
import { VIEWER_ACTIONS, type ViewerActionId } from '$lib/viewerActions';
import { messageStore } from '$lib/stores/messages.svelte';
import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';
import { draftStore } from '$lib/stores/draft.svelte';
import { folderStore } from '$lib/stores/folders.svelte';
import { uiStore } from '$lib/stores/ui.svelte';
import { eventEditor } from '$lib/stores/eventEditor.svelte';
import { printMessage } from '$lib/print';
import type { MenuItem } from '$lib/stores/contextMenu.svelte';

export type RespondMode = 'reply' | 'replyAll' | 'forward';

/** Reply, reply all or forward (opening the message first, so the compose pane is its). */
export async function respond(m: MessageSummary, mode: RespondMode) {
  uiStore.openReading();
  if (messageStore.selectedId !== m.id) await messageStore.select(m.id);
  const html = messageStore.selectedBody?.html != null;
  if (mode === 'forward') draftStore.openForward(m.account_id, m, html);
  else draftStore.openReply(m.account_id, m, html, mode === 'replyAll');
}

export function toggleRead(m: MessageSummary) {
  messageStore.setRead(m.id, !m.is_read);
}

export function toggleFlag(m: MessageSummary) {
  const state = messageFlagsStore.getFlags(m.id).flagState;
  messageFlagsStore.setFlagState(m.id, state === 'flagged' ? null : 'flagged');
}

/** The label for an action on this message (toggles say what they'll do). */
export function actionLabel(id: ViewerActionId, m: MessageSummary): string {
  const flags = messageFlagsStore.getFlags(m.id);
  switch (id) {
    case 'markUnread': return m.is_read ? 'Mark unread' : 'Mark read';
    case 'flag':       return flags.flagState === 'flagged' ? 'Unflag' : 'Flag';
    case 'pin':        return flags.isPinned ? 'Unpin' : 'Pin';
    case 'report':     return inJunk(m) ? 'Not junk' : 'Report';
    default:           return VIEWER_ACTIONS.find(a => a.id === id)?.label ?? id;
  }
}

/** Whether a message is in its account's Junk folder. */
export function inJunk(m: MessageSummary): boolean {
  return folderStore.findSpecial(m.account_id, 'Junk')?.id === m.folder_id;
}

/**
 * Report items for messages: Report junk / Report phishing, or Not junk
 * when they're all in Junk already.
 */
export function reportItems(ids: number[]): MenuItem[] {
  const all = ids.map(id => messageStore.find(id)).filter((m): m is MessageSummary => !!m);
  if (all.length > 0 && all.every(inJunk)) {
    return [{ label: 'Not junk', icon: 'inbox', action: () => messageStore.report(ids, 'not_junk') }];
  }
  return [
    { label: 'Report junk', icon: 'junk', action: () => messageStore.report(ids, 'junk') },
    { label: 'Report phishing', icon: 'shield', action: () => messageStore.report(ids, 'phishing') },
  ];
}

/** Run an action (`tag` and `report` need the bar's button, so the caller handles them). */
export function runAction(id: Exclude<ViewerActionId, 'tag' | 'report'>, m: MessageSummary) {
  switch (id) {
    case 'reply':      return respond(m, 'reply');
    case 'replyAll':   return respond(m, 'replyAll');
    case 'forward':    return respond(m, 'forward');
    case 'markUnread': return toggleRead(m);
    case 'flag':       return toggleFlag(m);
    case 'pin':        return messageFlagsStore.togglePin(m.id);
    case 'addToCalendar': return eventEditor.addFromMessage(m);
    case 'print':      return printMessage(m);
    case 'delete':     return messageStore.remove(m.id);
  }
}

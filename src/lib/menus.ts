// Right-click menus for folders, accounts and messages.

import { api, errorMessage, type Folder, type MessageSummary } from '$lib/api';
import { contextMenu, type MenuItem } from '$lib/stores/contextMenu.svelte';
import { accountStore } from '$lib/stores/accounts.svelte';
import { folderStore } from '$lib/stores/folders.svelte';
import { folderDialog } from '$lib/stores/folderDialog.svelte';
import { messageStore } from '$lib/stores/messages.svelte';
import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';
import { settingsStore } from '$lib/stores/settings.svelte';
import { syncStore } from '$lib/stores/sync.svelte';
import { tagPopover } from '$lib/stores/tagPopover.svelte';
import { uiStore } from '$lib/stores/ui.svelte';
import { eventEditor } from '$lib/stores/eventEditor.svelte';
import { openFolder, openUnified } from '$lib/components/sidebar/openFolder';
import { reportItems, respond } from '$lib/messageActions';
import { isGmailSystem, isLocked, leafName } from '$lib/folderActions';
import { SOFT_COLORS } from '$lib/avatars';

/** Folder icon colours: muted ones that suit the themes, plus a couple of brighter ones. */
export const FOLDER_COLORS = [
  '#c8a882', '#7ba7cc', '#6aa876', '#c99a4b', '#d4614e', '#9b7eb8', '#7ab8b0', '#b87a9a', '#e0b341', '#5b8def',
];

async function markRead(accountId: string, folderId: string) {
  try {
    await api.markFolderRead(accountId, folderId);
  } catch (e) {
    messageStore.actionError = `Couldn't mark all as read: ${errorMessage(e)}`;
  }
}

/** Show the list's rows from that folder as read right away (sync's refresh catches up the rest). */
function markLoadedRead(accountId: string, folderId: string) {
  for (const m of messageStore.messages) {
    if (m.account_id === accountId && m.folder_id === folderId) m.is_read = true;
  }
}

/** `inFavorites`: opened from Favorites, so Move up / down move it there. */
export function folderMenu(accountId: string, folder: Folder, { inFavorites = false } = {}): MenuItem[] {
  const favorite = folderStore.isFavorite(accountId, folder.id);
  const email = accountStore.accounts.find(a => a.id === accountId)?.email ?? '';
  const locked = isLocked(folder, folderStore.getFolders(accountId));
  return [
    { kind: 'header', label: `${leafName(folder)} · ${email}` },
    { label: 'Open', icon: 'open', action: () => openFolder(accountId, folder.id) },
    { label: 'Sync folder', icon: 'refresh', action: () => api.syncNow(accountId, folder.id) },
    {
      label: 'Mark all as read',
      icon: 'mailOpen',
      disabled: (folder.unread_count ?? 0) === 0,
      action: () => {
        markLoadedRead(accountId, folder.id);
        markRead(accountId, folder.id);
      },
    },
    { kind: 'separator' },
    {
      label: favorite ? 'Remove from Favorites' : 'Add to Favorites',
      icon: 'star',
      action: () => folderStore.toggleFavorite(accountId, folder.id),
    },
    {
      label: 'Move up',
      icon: 'arrowUp',
      disabled: !folderStore.canMoveFolder(accountId, folder.id, -1, inFavorites),
      action: () => folderStore.moveFolder(accountId, folder.id, -1, inFavorites),
    },
    {
      label: 'Move down',
      icon: 'arrowDown',
      disabled: !folderStore.canMoveFolder(accountId, folder.id, 1, inFavorites),
      action: () => folderStore.moveFolder(accountId, folder.id, 1, inFavorites),
    },
    { kind: 'separator' },
    {
      kind: 'colors',
      label: 'Color',
      value: folderStore.getColor(accountId, folder.id),
      colors: FOLDER_COLORS,
      pick: (color) => folderStore.setColor(accountId, folder.id, color),
    },
    { kind: 'separator' },
    {
      label: 'New subfolder…',
      icon: 'folderPlus',
      disabled: isGmailSystem(folder),
      action: () => folderDialog.open('create', accountId, folder),
    },
    // Built-in folders (Inbox, Sent, Trash, ...) stay as they are.
    { label: 'Rename…', icon: 'pencil', disabled: locked, action: () => folderDialog.open('rename', accountId, folder) },
    { label: 'Move to…', icon: 'folderMove', disabled: locked, action: () => folderDialog.open('move', accountId, folder) },
    {
      label: 'Delete folder…',
      icon: 'trash',
      danger: true,
      disabled: locked,
      action: () => folderDialog.open('delete', accountId, folder),
    },
  ];
}

export function unifiedMenu(): MenuItem[] {
  return [
    { kind: 'header', label: 'All Inboxes' },
    { label: 'Open', icon: 'open', action: openUnified },
    {
      label: 'Mark all as read',
      icon: 'mailOpen',
      disabled: folderStore.unifiedUnread === 0,
      action: () => {
        for (const s of folderStore.unifiedSources) {
          markLoadedRead(s.account_id, s.folder_id);
          markRead(s.account_id, s.folder_id);
        }
      },
    },
    { kind: 'separator' },
    {
      label: 'Choose accounts…',
      icon: 'settings',
      action: () => uiStore.openSettings({ type: 'general', category: 'accounts' }),
    },
  ];
}

export function accountMenu(accountId: string): MenuItem[] {
  const account = accountStore.accounts.find(a => a.id === accountId);
  const shown = accountStore.mailAccounts;
  const i = shown.findIndex(a => a.id === accountId);
  const excluded = settingsStore.general.unifiedExcluded;
  const inUnified = !excluded.includes(accountId);
  return [
    { kind: 'header', label: accountStore.name(account) },
    {
      label: 'Sync now',
      icon: 'refresh',
      disabled: syncStore.isSyncing(accountId),
      action: () => syncStore.triggerSync(accountId),
    },
    {
      label: folderStore.isMoreExpanded(accountId) ? 'Hide folders' : 'Show folders',
      icon: 'folder',
      action: () => folderStore.toggleMoreExpanded(accountId),
    },
    { label: 'New folder…', icon: 'folderPlus', action: () => folderDialog.open('create', accountId, null) },
    ...(shown.length > 1
      ? [{
          label: 'Show in All Inboxes',
          checked: inUnified,
          icon: 'inboxes' as const,
          action: () => settingsStore.setGeneral({
            unifiedExcluded: inUnified ? [...excluded, accountId] : excluded.filter(id => id !== accountId),
          }),
        }]
      : []),
    { kind: 'separator' },
    // The letter icon's colour (when accounts show letters).
    ...(settingsStore.general.accountIcons === 'letters'
      ? [{
          kind: 'colors' as const,
          label: 'Icon color',
          value: settingsStore.getAccountSettings(accountId).iconColor,
          colors: SOFT_COLORS,
          pick: (color: string | null) => settingsStore.setAccountSettings(accountId, { iconColor: color }),
        }, { kind: 'separator' as const }]
      : []),
    { label: 'Move up', icon: 'arrowUp', disabled: i <= 0, action: () => accountStore.move(accountId, -1, shown) },
    {
      label: 'Move down',
      icon: 'arrowDown',
      disabled: i === -1 || i >= shown.length - 1,
      action: () => accountStore.move(accountId, 1, shown),
    },
    { kind: 'separator' },
    {
      label: 'Account settings',
      icon: 'settings',
      action: () => uiStore.openSettings({ type: 'account', accountId }),
    },
  ];
}

/**
 * Menu for a message row.  `open` opens it the way a click does.  When the
 * row is part of a multi-selection, the actions apply to the selection.  A
 * list row stands for its conversation (Delete removes it all); `single`
 * (a message shown inside an expanded conversation) is just that message.
 */
export function messageMenu(m: MessageSummary, open: (id: number) => void, single = false): MenuItem[] {
  if (messageStore.multiSelected && messageStore.isSelected(m.id)) {
    const ids = messageStore.selectedIds();
    const n = ids.length;
    return [
      { kind: 'header', label: `${n} messages` },
      { label: 'Mark as read', icon: 'mailOpen', action: () => messageStore.setReadMany(ids, true) },
      { label: 'Mark as unread', icon: 'mail', action: () => messageStore.setReadMany(ids, false) },
      {
        label: 'Flag',
        icon: 'flag',
        action: () => ids.forEach(id => messageFlagsStore.setFlagState(id, 'flagged')),
      },
      { label: 'Clear flag', action: () => ids.forEach(id => messageFlagsStore.setFlagState(id, null)) },
      {
        label: 'Tags…',
        icon: 'tag',
        action: () => tagPopover.open(
          ids.flatMap(id => {
            const msg = messageStore.find(id);
            return msg ? [{ id, accountId: msg.account_id }] : [];
          }),
          contextMenu.point,
        ),
      },
      { kind: 'separator' },
      ...reportItems(ids),
      { label: `Delete ${n} messages`, icon: 'trash', danger: true, hint: 'Del', action: () => messageStore.removeSelected() },
    ];
  }

  const flags = messageFlagsStore.getFlags(m.id);
  const row = single ? undefined : messageStore.rowOf(m.id);
  const isThread = !!m.conversation_id && (m.thread_count > 1 || (row?.members.length ?? 0) > 1)
    && settingsStore.general.conversationView && !messageStore.searching;
  return [
    ...(messageStore.selectedId !== m.id ? [{ label: 'Open', icon: 'open' as const, action: () => open(m.id) }] : []),
    { label: 'Reply', icon: 'reply', action: () => respond(m, 'reply') },
    { label: 'Reply all', icon: 'replyAll', action: () => respond(m, 'replyAll') },
    { label: 'Forward', icon: 'forward', action: () => respond(m, 'forward') },
    ...(isThread && row
      ? [{
          label: messageStore.isExpanded(m) ? 'Hide conversation' : 'Show conversation',
          icon: 'thread' as const,
          action: () => messageStore.toggleExpanded(m),
        }]
      : []),
    { kind: 'separator' },
    m.is_read
      ? { label: 'Mark as unread', icon: 'mail', action: () => messageStore.setRead(m.id, false) }
      : { label: 'Mark as read', icon: 'mailOpen', action: () => messageStore.setRead(m.id, true) },
    flags.flagState === 'flagged'
      ? { label: 'Mark complete', icon: 'check', action: () => messageFlagsStore.setFlagState(m.id, 'done') }
      : { label: 'Flag', icon: 'flag', action: () => messageFlagsStore.setFlagState(m.id, 'flagged') },
    ...(flags.flagState !== null
      ? [{ label: 'Clear flag', action: () => messageFlagsStore.setFlagState(m.id, null) }]
      : []),
    {
      label: (row?.pinned ?? flags.isPinned) ? 'Unpin' : 'Pin to top',
      icon: 'pin',
      action: () => (row ? messageStore.togglePinRow(m.id) : messageFlagsStore.togglePin(m.id)),
    },
    {
      label: flags.tags.length ? 'Tags…' : 'Add tag…',
      icon: 'tag',
      action: () => tagPopover.open([{ id: m.id, accountId: m.account_id }], contextMenu.point),
    },
    { label: 'Add to calendar', icon: 'calendar', action: () => eventEditor.addFromMessage(m) },
    { kind: 'separator' },
    ...reportItems(row ? messageStore.withConversations([m.id]) : [m.id]),
    {
      label: row && row.members.length > 1 ? `Delete conversation (${row.members.length})` : 'Delete',
      icon: 'trash',
      danger: true,
      hint: 'Del',
      action: () => (row ? messageStore.removeRow(m.id) : messageStore.remove(m.id)),
    },
  ];
}

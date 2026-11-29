// Creating, renaming, moving and deleting folders, and keeping the sidebar's
// settings (favorites, order, colours, the open folder) with them.

import { api, type Account, type Folder, type FolderIdChange } from '$lib/api';
import { folderStore } from '$lib/stores/folders.svelte';
import { openFolder } from '$lib/components/sidebar/openFolder';

// ── Paths (folder names are paths, split on the delimiter) ──────────────────

/** The folder's own name: the last part of its path. */
export function leafName(f: Folder): string {
  return f.name.split(f.delimiter ?? '/').pop() ?? f.name;
}

/** Its parent's path (`Projects/2024`), or null at the top. */
export function parentPath(f: Folder): string | null {
  const i = f.name.lastIndexOf(f.delimiter ?? '/');
  return i > 0 ? f.name.slice(0, i) : null;
}

/** `inner` is somewhere below `outer`. */
export function isWithin(inner: Folder, outer: Folder): boolean {
  return inner.name.startsWith(outer.name + (outer.delimiter ?? '/'));
}

/** Built-in, or holding a built-in folder: can't be renamed, moved or deleted. */
export function isLocked(folder: Folder, folders: Folder[]): boolean {
  return !!folder.system || folders.some(f => f.system && isWithin(f, folder));
}

/** Gmail's `[Gmail]` and the labels in it: nothing can go there. */
export function isGmailSystem(f: Folder): boolean {
  return /^\[(Gmail|Google Mail)\](\/|$)/.test(f.name);
}

export function isGmail(account: Account): boolean {
  return account.provider === 'gmail' || /(^|\.)(gmail|googlemail)\.com$/i.test(account.config.imap.host);
}

/** The account's Trash (the one the app uses). */
function trashOf(folders: Folder[]): Folder | undefined {
  return folders.find(f => f.system && f.special_use === 'Trash');
}

/** What deleting `folder` will do, for the confirmation. */
export function deleteEffect(account: Account, folder: Folder, folders: Folder[]): { text: string; forGood: boolean } {
  const subs = folders.filter(f => isWithin(f, folder)).length;
  const name = `“${leafName(folder)}”`;
  const what = subs ? `${name} and its ${subs} subfolder${subs === 1 ? '' : 's'}` : name;
  const trash = trashOf(folders);
  if (!trash || isWithin(folder, trash)) {
    return { text: `${what} will be deleted for good, with all the mail in ${subs ? 'them' : 'it'}. This can't be undone.`, forGood: true };
  }
  if (account.provider === 'outlook') {
    return { text: `${what} will move to ${leafName(trash)}, with all the mail in ${subs ? 'them' : 'it'}. You can move it back from there.`, forGood: false };
  }
  if (isGmail(account)) {
    return { text: `The label${subs ? 's' : ''} will be removed from Gmail. The mail stays in All Mail and under any other labels it has.`, forGood: false };
  }
  return { text: `All the mail in ${what} will move to ${leafName(trash)}, then the folder${subs ? 's' : ''} will be deleted.`, forGood: false };
}

// ── Actions ─────────────────────────────────────────────────────────────────

/**
 * Settings follow folders whose ids changed, and the open folder re-opens
 * under its new id.  Safe to call twice (the change event and the result).
 */
export function followRenames(accountId: string, changes: FolderIdChange[]) {
  const reopened = folderStore.applyIdChanges(accountId, changes);
  if (reopened) openFolder(accountId, reopened);
}

export async function createFolder(accountId: string, parent: Folder | null, name: string) {
  const id = await api.createFolder(accountId, parent?.id ?? null, name);
  await folderStore.load(accountId);
  folderStore.placeNewFolder(accountId, id, parent?.id ?? null);
}

export async function renameFolder(accountId: string, folder: Folder, name: string) {
  followRenames(accountId, await api.renameFolder(accountId, folder.id, name));
  await folderStore.load(accountId);
}

export async function moveFolder(accountId: string, folder: Folder, parent: Folder | null) {
  followRenames(accountId, await api.moveFolder(accountId, folder.id, parent?.id ?? null));
  await folderStore.load(accountId);
}

export async function deleteFolder(accountId: string, folder: Folder) {
  const open = folderStore.getFolders(accountId).find(f => folderStore.isActive(accountId, f.id));
  const wasOpen = !!open && (open.id === folder.id || isWithin(open, folder));
  await api.deleteFolder(accountId, folder.id);
  await folderStore.load(accountId);
  const inbox = folderStore.findSpecial(accountId, 'Inbox');
  if (wasOpen && inbox) openFolder(accountId, inbox.id);
}

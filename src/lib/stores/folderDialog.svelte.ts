// The folder dialog (new folder, rename, move, delete): one at a time,
// shown by `FolderDialog.svelte`.

import type { Folder } from '$lib/api';

export type FolderDialogKind = 'create' | 'rename' | 'move' | 'delete';

interface Pending {
  kind:      FolderDialogKind;
  accountId: string;
  /** The folder acted on; for `create`, the parent (`null`: top level). */
  folder:    Folder | null;
}

class FolderDialogStore {
  pending = $state<Pending | null>(null);

  open(kind: FolderDialogKind, accountId: string, folder: Folder | null) {
    this.pending = { kind, accountId, folder };
  }

  close() {
    this.pending = null;
  }
}

export const folderDialog = new FolderDialogStore();

import type { Folder } from '$lib/utils/tauri';
import { getFolders } from '$lib/utils/tauri';

class FolderStore {
  folders = $state<Folder[]>([]);
  activeFolder = $state('INBOX');
  loading = $state(false);

  async load(accountId: string) {
    this.loading = true;
    try {
      this.folders = await getFolders(accountId);
    } catch (e) {
      console.error('Failed to load folders:', e);
    } finally {
      this.loading = false;
    }
  }

  setActive(folderName: string) {
    this.activeFolder = folderName;
  }
}

export const folderStore = new FolderStore();

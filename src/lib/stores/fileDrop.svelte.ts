// Files dropped from the file manager where Tauri reports file drops itself
// (Linux; Windows turns that off, and the page's own drop handler attaches
// them).  There the page sees the drag but never the drop, and WebKitGTK only
// gives it the files' addresses: the draft the drag was last over asks the
// backend to attach "the files just dropped" (src-tauri/src/dropped.rs).
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { draftStore } from '$lib/stores/draft.svelte';

/** Tauri reports file drops (not on Windows: tauri.windows.conf.json). */
export const nativeFileDrops = !/Windows/i.test(navigator.userAgent);

/** A drop counts for the draft the drag was over this recently. */
const OVER_WITHIN_MS = 1500;

class FileDropStore {
  private target: { draftId: string; at: number } | null = null;
  /** Bumped when a file drag ends (dropped or left): panes hide their overlay. */
  ended = $state(0);

  /** A file drag is over this draft's pane. */
  over(draftId: string) {
    this.target = { draftId, at: Date.now() };
  }

  /** Listen for Tauri's drop events (once, at start-up). */
  async start() {
    if (!nativeFileDrops) return;
    try {
      await getCurrentWebview().onDragDropEvent(({ payload }) => {
        if (payload.type !== 'drop' && payload.type !== 'leave') return;
        this.ended++;
        const target = this.target;
        this.target = null;
        if (payload.type === 'drop' && target && Date.now() - target.at < OVER_WITHIN_MS) {
          draftStore.attachDropped(target.draftId);
        }
      });
    } catch (e) {
      // Not running in Tauri (the browser preview).
      console.debug('file drops: no Tauri drop events', e);
    }
  }
}

export const fileDropStore = new FileDropStore();

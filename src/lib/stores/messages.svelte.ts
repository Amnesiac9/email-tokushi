import type { MessageMeta, MessageBody } from '$lib/utils/tauri';
import { getMessages, getMessagesCached, getMessageBody } from '$lib/utils/tauri';

class MessageStore {
  messages    = $state<MessageMeta[]>([]);
  selectedUid = $state<number | null>(null);
  selectedBody = $state<MessageBody | null>(null);
  loading     = $state(false);
  bodyLoading = $state(false);
  bodyError   = $state<string | null>(null);

  selectedMessage = $derived(
    this.messages.find(m => m.uid === this.selectedUid)
  );

  /**
   * Load messages with a stale-while-revalidate strategy:
   *   1. Show locally-cached messages immediately (no spinner if cache is warm).
   *   2. Fetch from IMAP in the background.
   *   3. Replace the list with fresh IMAP data (authoritative).
   *      Exception: if there is a currently-selected message with a loaded body
   *      that isn't in the fresh top-N window, keep it pinned so the viewer
   *      doesn't collapse mid-read.
   */
  async load(accountId: string, folder: string, offset = 0, limit = 50) {
    // ── 1. Show cached data immediately ─────────────────────────────────────
    try {
      const cached = await getMessagesCached(accountId, folder, offset, limit);
      if (cached.length > 0) {
        this.messages = offset === 0
          ? cached
          : [...this.messages, ...cached];
      }
    } catch {
      // Cache miss / DB error — not fatal, fall through to live fetch
    }

    // Show spinner only if we have nothing to display yet
    if (this.messages.length === 0) this.loading = true;

    // ── 2. Live fetch ────────────────────────────────────────────────────────
    try {
      const fresh = await getMessages(accountId, folder, offset, limit);
      if (offset === 0) {
        // Fresh IMAP data is authoritative — replace the list outright.
        // But if the user has a message open with a loaded body that happens to
        // fall outside the fresh top-N window, keep it visible so the viewer
        // isn't disrupted.
        const pinnedUid = this.selectedUid;
        const hasPinnedBody = pinnedUid !== null && this.selectedBody !== null;
        const pinnedInFresh = fresh.some(m => m.uid === pinnedUid);

        if (hasPinnedBody && !pinnedInFresh) {
          const pinned = this.messages.find(m => m.uid === pinnedUid);
          const withPinned = pinned ? [...fresh, pinned] : fresh;
          this.messages = withPinned.sort(
            (a, b) => new Date(b.date).getTime() - new Date(a.date).getTime()
          );
        } else {
          this.messages = fresh;
        }
      } else {
        this.messages = [...this.messages, ...fresh];
      }
    } catch (e) {
      // IMAP failed but we may have cached messages — don't surface the error
      // if we already have something to show.
      if (this.messages.length === 0) {
        console.error('Failed to load messages:', e);
      }
    } finally {
      this.loading = false;
    }
  }

  async select(accountId: string, uid: number, folder: string) {
    this.selectedUid  = uid;
    this.selectedBody = null;
    this.bodyError    = null;
    this.bodyLoading  = true;
    try {
      this.selectedBody = await getMessageBody(accountId, uid, folder);
    } catch (e) {
      const msg = String(e);
      // If the server says this UID doesn't exist in the folder, remove it from
      // the list silently — it was moved or deleted since the cache was built.
      if (msg.includes('not found') || msg.includes('not in folder')) {
        this.messages   = this.messages.filter(m => m.uid !== uid);
        this.selectedUid  = null;
        this.selectedBody = null;
        // bodyError intentionally not set — the message just disappears cleanly
      } else {
        this.bodyError = msg;
        console.error('Failed to load message body:', e);
      }
    } finally {
      this.bodyLoading = false;
    }
  }

  clear() {
    this.messages     = [];
    this.selectedUid  = null;
    this.selectedBody = null;
    this.bodyError    = null;
  }
}

export const messageStore = new MessageStore();

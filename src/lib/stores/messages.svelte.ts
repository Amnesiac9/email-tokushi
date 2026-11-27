import type { MessageMeta, MessageBody } from '$lib/utils/tauri';
import { getMessages, getMessagesCached, getMessageBody, getMessageImages, setMessageRead } from '$lib/utils/tauri';
import { settingsStore } from '$lib/stores/settings.svelte';
import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';

class MessageStore {
  messages       = $state<MessageMeta[]>([]);
  selectedUid    = $state<number | null>(null);
  selectedBody   = $state<MessageBody | null>(null);
  selectedImages = $state<Record<string, string>>({});
  loading        = $state(false);
  loadingMore    = $state(false);
  hasMore        = $state(true);
  bodyLoading    = $state(false);
  bodyError      = $state<string | null>(null);

  private markReadTimer: ReturnType<typeof setTimeout> | null = null;

  selectedMessage = $derived(
    this.messages.find(m => m.uid === this.selectedUid)
  );

  /**
   * Load messages with a stale-while-revalidate strategy:
   *   1. Show locally-cached messages immediately (no spinner if cache is warm).
   *   2. Fetch from IMAP in the background.
   *   3. Replace the list with fresh IMAP data (authoritative).
   */
  async load(accountId: string, folder: string, offset = 0, limit = 50) {
    // ── 1. Show cached data immediately ─────────────────────────────────────
    try {
      const cached = await getMessagesCached(accountId, folder, offset, limit);
      for (const msg of cached) {
        messageFlagsStore.syncFromImap(
          accountId, folder, msg.uid, msg.is_flagged, msg.is_pinned, msg.is_completed,
        );
      }
      if (cached.length > 0) {
        this.messages = offset === 0 ? cached : [...this.messages, ...cached];
      }
    } catch {
      // Cache miss / DB error — not fatal
    }

    if (this.messages.length === 0) this.loading = true;

    // ── 2. Live fetch ────────────────────────────────────────────────────────
    try {
      const fresh = await getMessages(accountId, folder, offset, limit);

      // Sync IMAP flag/pin state into the local flags store so Outlook changes
      // made in other clients are reflected here after a refresh.
      for (const msg of fresh) {
        messageFlagsStore.syncFromImap(
          accountId, folder, msg.uid, msg.is_flagged, msg.is_pinned, msg.is_completed,
        );
      }

      if (offset === 0) {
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
        this.hasMore = fresh.length >= limit;
      } else {
        this.messages = [...this.messages, ...fresh];
      }
    } catch (e) {
      if (this.messages.length === 0) console.error('Failed to load messages:', e);
    } finally {
      this.loading = false;
    }
  }

  /**
   * Re-read the visible list from the local cache after background sync
   * changed it (new mail, deletions, flag changes made elsewhere).  Keeps the
   * currently loaded depth and never touches IMAP.
   */
  async refreshFromCache(accountId: string, folder: string, isStillActive: () => boolean) {
    const limit = Math.max(50, this.messages.length);
    try {
      const cached = await getMessagesCached(accountId, folder, 0, limit);
      if (!isStillActive()) return;

      for (const msg of cached) {
        messageFlagsStore.syncFromImap(
          accountId, folder, msg.uid, msg.is_flagged, msg.is_pinned, msg.is_completed,
        );
      }

      // Don't yank the message the user is reading out of the list.
      const sel = this.selectedUid;
      const selected = sel !== null && this.selectedBody !== null && !cached.some(m => m.uid === sel)
        ? this.messages.find(m => m.uid === sel)
        : undefined;
      this.messages = selected
        ? [...cached, selected].sort((a, b) => new Date(b.date).getTime() - new Date(a.date).getTime())
        : cached;
      this.hasMore = cached.length >= limit;
    } catch (e) {
      console.error('Failed to refresh messages from cache:', e);
    }
  }

  async loadMore(accountId: string, folder: string, limit = 50) {
    if (this.loadingMore || this.loading || !this.hasMore) return;
    this.loadingMore = true;
    try {
      const offset = this.messages.length;
      const more = await getMessagesCached(accountId, folder, offset, limit);
      for (const msg of more) {
        messageFlagsStore.syncFromImap(
          accountId, folder, msg.uid, msg.is_flagged, msg.is_pinned, msg.is_completed,
        );
      }
      if (more.length > 0) {
        const existingUids = new Set(this.messages.map(m => m.uid));
        const fresh = more.filter(m => !existingUids.has(m.uid));
        if (fresh.length > 0) {
          this.messages = [...this.messages, ...fresh];
        }
      }
      this.hasMore = more.length >= limit;
    } catch (e) {
      console.error('Failed to load more messages:', e);
    } finally {
      this.loadingMore = false;
    }
  }

  async select(accountId: string, uid: number, folder: string) {
    // Cancel any pending mark-as-read from previous selection
    if (this.markReadTimer) { clearTimeout(this.markReadTimer); this.markReadTimer = null; }

    this.selectedUid    = uid;
    this.selectedBody   = null;
    this.selectedImages = {};
    this.bodyError      = null;
    this.bodyLoading    = true;

    // Mark as read based on settings (0 = instantly, >0 = delay in seconds, -1 = never)
    const delay = settingsStore.general.markReadAfter;
    if (delay === 0) {
      this.markRead(accountId, folder, uid);
    } else if (delay > 0) {
      this.markReadTimer = setTimeout(() => {
        this.markReadTimer = null;
        if (this.selectedUid === uid) this.markRead(accountId, folder, uid);
      }, delay * 1000);
    }

    try {
      this.selectedBody = await getMessageBody(accountId, uid, folder);
    } catch (e) {
      const msg = String(e);
      if (msg.includes('not found') || msg.includes('not in folder')) {
        this.messages     = this.messages.filter(m => m.uid !== uid);
        this.selectedUid  = null;
        this.selectedBody = null;
      } else {
        this.bodyError = msg;
        console.error('Failed to load message body:', e);
      }
      return;
    } finally {
      this.bodyLoading = false;
    }

    // Body is showing — now load images lazily (fast DB read; no IMAP).
    // Retry briefly in case the background image-cache write is still in flight.
    this.loadImages(accountId, uid, folder);
  }

  /** Mark a message read locally and on the server (no-op if already read). */
  private markRead(accountId: string, folder: string, uid: number) {
    const msg = this.messages.find(m => m.uid === uid);
    if (!msg || msg.is_read) return;
    msg.is_read = true;
    setMessageRead(accountId, folder, uid, true).catch(e => {
      console.error('Failed to mark message as read on server:', e);
    });
  }

  private async loadImages(accountId: string, uid: number, folder: string) {
    // Try immediately, then back off a couple of times in case the parse task
    // hasn't finished writing to the image cache yet (should be < 50 ms).
    for (const delay of [0, 150, 400]) {
      if (delay > 0) await new Promise<void>(r => setTimeout(r, delay));
      if (this.selectedUid !== uid) return; // user moved on

      try {
        const images = await getMessageImages(accountId, uid, folder);
        if (Object.keys(images).length > 0) {
          this.selectedImages = images;
          return;
        }
      } catch {
        // ignore — images just won't substitute
      }
    }
  }

  clear() {
    if (this.markReadTimer) { clearTimeout(this.markReadTimer); this.markReadTimer = null; }
    this.messages       = [];
    this.selectedUid    = null;
    this.selectedBody   = null;
    this.selectedImages = {};
    this.bodyError      = null;
    this.hasMore        = true;
    this.loadingMore    = false;
  }
}

export const messageStore = new MessageStore();

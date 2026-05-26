import type { MessageMeta, MessageBody } from '$lib/utils/tauri';
import { getMessages, getMessageBody } from '$lib/utils/tauri';

class MessageStore {
  messages = $state<MessageMeta[]>([]);
  selectedUid = $state<number | null>(null);
  selectedBody = $state<MessageBody | null>(null);
  loading = $state(false);
  bodyLoading = $state(false);

  get selectedMessage(): MessageMeta | undefined {
    return this.messages.find(m => m.uid === this.selectedUid);
  }

  async load(accountId: string, folder: string, offset = 0, limit = 50) {
    this.loading = true;
    try {
      const msgs = await getMessages(accountId, folder, offset, limit);
      this.messages = offset === 0 ? msgs : [...this.messages, ...msgs];
    } catch (e) {
      console.error('Failed to load messages:', e);
    } finally {
      this.loading = false;
    }
  }

  async select(accountId: string, uid: number, folder: string) {
    this.selectedUid = uid;
    this.selectedBody = null;
    this.bodyLoading = true;
    try {
      this.selectedBody = await getMessageBody(accountId, uid, folder);
    } catch (e) {
      console.error('Failed to load message body:', e);
    } finally {
      this.bodyLoading = false;
    }
  }

  clear() {
    this.messages = [];
    this.selectedUid = null;
    this.selectedBody = null;
  }
}

export const messageStore = new MessageStore();

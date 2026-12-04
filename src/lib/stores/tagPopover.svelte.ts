// The tag list opened from a message's right-click menu (Tag…), at the
// place the menu was opened.

interface TagTarget {
  accountId: string;
  messageId: number;
  x:         number;
  y:         number;
}

class TagPopoverStore {
  target = $state<TagTarget | null>(null);

  open(accountId: string, messageId: number, at: { x: number; y: number }) {
    this.target = { accountId, messageId, ...at };
  }

  close() {
    this.target = null;
  }
}

export const tagPopover = new TagPopoverStore();

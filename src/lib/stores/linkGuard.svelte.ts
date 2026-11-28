// Web links in emails open only after the user confirms, having seen where
// they really go (`checkLink`).

import { checkLink, type LinkCheck } from '$lib/linkCheck';

interface Pending extends LinkCheck {
  /** The address that opens (the wrapper's, so its checks still run). */
  href: string;
  open: () => void;
}

class LinkGuard {
  pending = $state<Pending | null>(null);

  /** Ask before opening `url` (a link whose visible text is `text`). */
  confirm(url: URL, text: string, open: () => void) {
    this.pending = { ...checkLink(url, text), href: url.href, open };
  }

  proceed() {
    const p = this.pending;
    this.pending = null;
    p?.open();
  }

  cancel() {
    this.pending = null;
  }
}

export const linkGuard = new LinkGuard();

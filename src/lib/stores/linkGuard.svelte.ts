// Links whose visible text names a different site than they go to (a common
// phishing trick) are confirmed before opening.

/** The host a link's visible text claims, if it looks like an address. */
function claimedHost(text: string): string | null {
  const t = text.trim().replace(/[)\].,;:!?]+$/, '');
  if (!t || /\s/.test(t) || !/[a-z0-9-]+\.[a-z]{2,}/i.test(t)) return null;
  try {
    return new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(t) ? t : `https://${t}`).hostname.toLowerCase();
  } catch {
    return null;
  }
}

/** The registrable part of a host, roughly (`mail.paypal.com` → `paypal.com`; keeps `x.co.uk`). */
function siteOf(host: string): string {
  const parts = host.replace(/^www\./, '').split('.');
  const twoPartTld = parts.length > 2 && parts[parts.length - 2].length <= 3 && parts[parts.length - 1].length === 2;
  return parts.slice(twoPartTld ? -3 : -2).join('.');
}

/** `{ claimed, actual }` hosts when the text says one site and the link goes to another. */
export function mismatchedLink(href: string, text: string): { claimed: string; actual: string } | null {
  const claimed = claimedHost(text);
  if (!claimed) return null;
  let actual: string;
  try {
    actual = new URL(href).hostname.toLowerCase();
  } catch {
    return null;
  }
  return siteOf(claimed) === siteOf(actual) ? null : { claimed, actual };
}

interface Pending {
  href:    string;
  claimed: string;
  actual:  string;
  open:    () => void;
}

class LinkGuard {
  pending = $state<Pending | null>(null);

  confirm(p: Pending) {
    this.pending = p;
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

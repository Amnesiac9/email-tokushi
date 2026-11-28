// Where a link from an email really goes: the address inside a redirect
// wrapper (Microsoft Safe Links, Google), and common phishing tricks.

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
export function siteOf(host: string): string {
  const parts = host.replace(/^www\./, '').split('.');
  const twoPartTld = parts.length > 2 && parts[parts.length - 2].length <= 3 && parts[parts.length - 1].length === 2;
  return parts.slice(twoPartTld ? -3 : -2).join('.');
}

/** The real destination of a known redirect wrapper, and the wrapper's name. */
function unwrapRedirect(url: URL): { target: URL; via: string } | null {
  const host = url.hostname.toLowerCase();
  let inner: string | null = null;
  let via = '';
  if (host.endsWith('.safelinks.protection.outlook.com')) {
    inner = url.searchParams.get('url');
    via = 'Microsoft Safe Links';
  } else if (/^(www\.)?google\.[a-z.]+$/.test(host) && url.pathname === '/url') {
    inner = url.searchParams.get('q') ?? url.searchParams.get('url');
    via = 'Google';
  }
  if (!inner) return null;
  try {
    const target = new URL(inner);
    return target.protocol === 'http:' || target.protocol === 'https:' ? { target, via } : null;
  } catch {
    return null;
  }
}

export interface LinkCheck {
  /** Where the link ends up (inside a known redirect wrapper, if any). */
  target:    URL;
  /** The redirect service in between (`Microsoft Safe Links`), if any. */
  via:       string | null;
  /** The site the link's text names, when it isn't where the link goes. */
  claimed:   string | null;
  /** The host has look-alike (non-Latin) characters, shown as `xn--…`. */
  lookalike: boolean;
  /** Text before an `@` in the address, which can pose as a site name. */
  userinfo:  boolean;
}

export function checkLink(url: URL, text: string): LinkCheck {
  const wrapped = unwrapRedirect(url);
  const target = wrapped?.target ?? url;
  const host = target.hostname.toLowerCase();
  const claimed = claimedHost(text);
  return {
    target,
    via:       wrapped?.via ?? null,
    claimed:   claimed && siteOf(claimed) !== siteOf(host) ? claimed : null,
    lookalike: host.split('.').some(label => label.startsWith('xn--')),
    userinfo:  target.username !== '' || target.password !== '',
  };
}

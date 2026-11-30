// Links clicked in an email (or the quoted original under a reply).

import { api } from '$lib/api';
import { draftStore } from '$lib/stores/draft.svelte';
import { settingsStore } from '$lib/stores/settings.svelte';
import { accountStore } from '$lib/stores/accounts.svelte';
import { linkGuard } from '$lib/stores/linkGuard.svelte';

/**
 * Open a link from an email: web links in the browser, once the user has
 * confirmed (seeing the real address); `mailto:` as a new email from
 * `accountId` (the account the email is in), or the default one.  Other
 * kinds of link (file:, app protocols) are ignored.
 */
export function openEmailLink(href: string, accountId?: string, text = '') {
  let url: URL;
  try {
    url = new URL(href);
  } catch {
    return;
  }
  if (url.protocol === 'http:' || url.protocol === 'https:') {
    linkGuard.confirm(url, text, () => api.openLink(url.href).catch(e => console.error('Could not open link:', e)));
    return;
  }
  if (url.protocol === 'mailto:') {
    const from = accountId ?? settingsStore.defaultAccountId ?? accountStore.mailAccounts[0]?.id;
    if (!from) return;
    const param = (k: string) => url.searchParams.get(k) ?? '';
    draftStore.openNew(from, {
      to:      decodeURIComponent(url.pathname),
      cc:      param('cc'),
      bcc:     param('bcc'),
      subject: param('subject'),
      body:    param('body'),
    });
  }
}

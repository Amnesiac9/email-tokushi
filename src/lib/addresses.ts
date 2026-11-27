// Recipient fields: `a@b.com, "Last, First" <c@d.com>; ...`.

export interface Address {
  name:    string;
  address: string;
}

/** Split a recipient field, respecting quotes and angle brackets. */
export function parseAddresses(field: string): Address[] {
  const entries: string[] = [];
  let current = '';
  let quoted = false;
  let angle = false;
  for (const c of field) {
    if (c === '"') quoted = !quoted;
    else if (c === '<' && !quoted) angle = true;
    else if (c === '>' && !quoted) angle = false;
    else if ((c === ',' || c === ';') && !quoted && !angle) {
      entries.push(current);
      current = '';
      continue;
    }
    current += c;
  }
  entries.push(current);
  return entries
    .map(e => e.trim())
    .filter(Boolean)
    .map(e => {
      const open = e.lastIndexOf('<');
      const close = e.lastIndexOf('>');
      if (open !== -1 && close > open) {
        return { name: e.slice(0, open).trim().replace(/^"|"$/g, '').trim(), address: e.slice(open + 1, close).trim() };
      }
      return { name: '', address: e.replace(/^"|"$/g, '') };
    })
    .filter(a => a.address);
}

export function formatAddress(a: Address): string {
  if (!a.name || a.name.toLowerCase() === a.address.toLowerCase()) return a.address;
  return /[,;"<>]/.test(a.name) ? `"${a.name.replace(/"/g, "'")}" <${a.address}>` : `${a.name} <${a.address}>`;
}

export function formatAddresses(list: Address[]): string {
  return list.map(formatAddress).join(', ');
}

/**
 * Recipients of a reply-all: the sender plus everyone in To, and Cc as it
 * was, without `self` (your own addresses) or anyone twice.
 */
export function replyAllRecipients(
  from: Address,
  to: string,
  cc: string,
  self: string[],
): { to: string; cc: string } {
  const mine = new Set(self.map(a => a.toLowerCase()));
  const seen = new Set<string>();
  const keep = (a: Address) => {
    const key = a.address.toLowerCase();
    if (mine.has(key) || seen.has(key)) return false;
    seen.add(key);
    return true;
  };
  const toList = [from, ...parseAddresses(to)].filter(keep);
  const ccList = parseAddresses(cc).filter(keep);
  // Replying to your own message: send to its original recipients.
  if (toList.length === 0 && ccList.length > 0) return { to: formatAddresses(ccList), cc: '' };
  return { to: formatAddresses(toList), cc: formatAddresses(ccList) };
}

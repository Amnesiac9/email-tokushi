// A message's From and Date lines, as the reading pane and the printed page show them.

import type { MessageSummary } from '$lib/api';

/** The sender's name, unless there's none or it only repeats the address. */
export function senderName(m: MessageSummary): string | null {
  return m.from_name && m.from_name.toLowerCase() !== m.from_address.toLowerCase() ? m.from_name : null;
}

export function formatFullDate(iso: string): string {
  return new Date(iso).toLocaleString([], {
    weekday: 'short', month: 'short', day: 'numeric',
    year: 'numeric', hour: '2-digit', minute: '2-digit',
  });
}

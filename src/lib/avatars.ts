// Letter icons: accounts (Settings → Appearance → Account icons: Letters) and
// senders in the message list.  Each gets a soft colour of its own, mixed
// with the theme's surfaces where it's drawn (`Avatar.svelte`), so it suits
// light and dark and every tint.

/** Mid-tone hues that stay soft once mixed toward the theme. */
export const SOFT_COLORS = [
  '#d9776b', // clay
  '#e0975a', // apricot
  '#cfae4f', // mustard
  '#8fb35a', // moss
  '#4fae86', // jade
  '#46a8b0', // teal
  '#5b9bd5', // sky
  '#7d86d9', // periwinkle
  '#a277cf', // lavender
  '#cf72aa', // orchid
  '#b98a6b', // walnut
  '#7f9aa8', // slate
];

/** FNV-1a: a stable number for a string. */
function hash(text: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return h >>> 0;
}

/** A soft colour of its own for `key` (an address, an account id): always the same one. */
export function softColor(key: string): string {
  return SOFT_COLORS[hash(key.trim().toLowerCase()) % SOFT_COLORS.length];
}

const firstLetter = (word: string) => [...word][0]?.toUpperCase() ?? '';

/**
 * Initials as Outlook shows them: first and last name, skipping middle
 * names ("Mary Ann Lee" → "ML"; "Lee, Mary Ann" → "ML"); one letter for a
 * single name; from the address when there's no name ("john.smith@…" → "JS").
 */
export function initials(name: string, address = ''): string {
  let clean = name
    .replace(/[([{<].*?[)\]}>]/g, ' ')        // "(Contoso)", "<addr>"
    .replace(/["'“”‘’]/g, '')
    .trim();
  if (clean.includes('@')) clean = '';
  // "Last, First Middle" → "First Middle Last"
  const comma = clean.match(/^([^,]+),\s*(.+)$/);
  if (comma) clean = `${comma[2]} ${comma[1]}`;
  let words = clean.split(/\s+/).filter(w => /\p{L}|\p{N}/u.test(w));
  if (!words.length) {
    const local = address.split('@')[0] ?? '';
    words = local.split(/[._\-+]+/).filter(w => /\p{L}|\p{N}/u.test(w));
  }
  if (!words.length) return '?';
  const letters = words.map(w => firstLetter(w.replace(/^[^\p{L}\p{N}]+/u, '')));
  return words.length === 1 ? letters[0] : `${letters[0]}${letters[letters.length - 1]}`;
}

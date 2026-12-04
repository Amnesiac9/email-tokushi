// The search box: what it understands (the backend parses it: crates/core
// src/search.rs), marking matches in the list, and the word being typed.

/** Properties offered as you type, as Outlook names them. */
export const SEARCH_OPERATORS: { key: string; hint: string; example: string }[] = [
  { key: 'from:',          hint: 'Sent by someone',              example: 'from:john@example.com' },
  { key: 'to:',            hint: 'Sent to someone',              example: 'to:anna' },
  { key: 'cc:',            hint: 'Copied to someone',            example: 'cc:team@' },
  { key: 'participants:',  hint: 'From or to someone',           example: 'participants:anna' },
  { key: 'subject:',       hint: 'Words in the subject',         example: 'subject:"q1 budget"' },
  { key: 'body:',          hint: 'Words in the message',         example: 'body:invoice' },
  { key: 'attachment:',    hint: 'Attached file name',           example: 'attachment:report*' },
  { key: 'has:attachment', hint: 'Has files attached',           example: 'has:attachment' },
  { key: 'is:unread',      hint: 'Not read yet',                 example: 'is:unread' },
  { key: 'is:flagged',     hint: 'Flagged',                      example: 'is:flagged' },
  { key: 'category:',      hint: 'Has a tag',                    example: 'category:Client' },
  { key: 'received:',      hint: 'A day, month, or range',       example: 'received:"last week"' },
  { key: 'before:',        hint: 'Received before a day',        example: 'before:2026-06-01' },
  { key: 'after:',         hint: 'Received after a day',         example: 'after:2026-06-01' },
];

/** Properties whose value is a person (suggestions complete the address). */
export const PERSON_KEYS = ['from', 'to', 'cc', 'bcc', 'participants', 'with'];

/** The word at the cursor: where it starts and ends, its property (`from`), and value. */
export interface SearchToken {
  start: number;
  end:   number;
  key:   string | null;
  value: string;
}

/** The token around `cursor` (a word, or `key:value`; quotes keep spaces). */
export function tokenAt(text: string, cursor: number): SearchToken {
  let span: [number, number] = [cursor, cursor];
  for (let i = 0; i < text.length;) {
    if (/\s/.test(text[i])) { i++; continue; }
    const start = i;
    let quoted = false;
    while (i < text.length && (quoted || !/\s/.test(text[i]))) {
      if (text[i] === '"') quoted = !quoted;
      i++;
    }
    if (cursor >= start && cursor <= i) { span = [start, i]; break; }
  }
  const [start, end] = span;
  const raw = text.slice(start, end).replace(/^-/, '');
  const m = raw.match(/^([a-z]+):(.*)$/i);
  return m
    ? { start, end, key: m[1].toLowerCase(), value: m[2].replace(/^"|"$/g, '') }
    : { start, end, key: null, value: raw.replace(/^"|"$/g, '') };
}

/** `text` with the token replaced by `replacement` (and a space after it). */
export function replaceToken(text: string, token: SearchToken, replacement: string): { text: string; cursor: number } {
  const negate = text[token.start] === '-' ? '-' : '';
  const before = text.slice(0, token.start) + negate + replacement;
  const after = text.slice(token.end).replace(/^\s*/, '');
  return { text: `${before} ${after}`.replace(/\s+$/, ' '), cursor: before.length + 1 };
}

export interface MarkedPart {
  text: string;
  mark: boolean;
}

/** `text` split into marked and plain parts: each of `words` found (any case). */
export function markParts(text: string, words: string[]): MarkedPart[] {
  const needles = words.map(w => w.trim()).filter(w => w.length >= 2);
  if (!needles.length || !text) return [{ text, mark: false }];
  const escaped = needles
    .sort((a, b) => b.length - a.length)
    .map(w => w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  const re = new RegExp(`(${escaped.join('|')})`, 'giu');
  const parts: MarkedPart[] = [];
  let last = 0;
  for (const m of text.matchAll(re)) {
    const at = m.index ?? 0;
    if (at > last) parts.push({ text: text.slice(last, at), mark: false });
    parts.push({ text: m[0], mark: true });
    last = at + m[0].length;
  }
  if (last < text.length) parts.push({ text: text.slice(last), mark: false });
  return parts;
}

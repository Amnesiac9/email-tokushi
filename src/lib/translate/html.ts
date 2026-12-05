// Email bodies for translation: the text to tell their language by, and a
// translated copy of the body.
//
// The body is translated block by block (paragraphs, table cells ...), each
// block's inner HTML in one go so the engine keeps its links and bold text
// in place.  The result is a new HTML body; the viewer cleans and frames it
// like the original (emailDocument), so translation adds no way in.

import type { MessageBody } from '$lib/api';

/** Never translated: code, and what isn't text. */
const SKIP = new Set([
  'SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'HEAD', 'TITLE', 'CODE', 'KBD', 'SAMP', 'VAR',
  'SVG', 'MATH', 'TEXTAREA', 'SELECT', 'OBJECT', 'IFRAME',
]);

/** Elements that flow inside a line of text (others start their own block). */
const INLINE = new Set([
  'A', 'ABBR', 'B', 'BDI', 'BDO', 'BIG', 'BR', 'CITE', 'DATA', 'DEL', 'DFN', 'EM', 'FONT', 'I', 'IMG', 'INS',
  'LABEL', 'MARK', 'NOBR', 'Q', 'S', 'SMALL', 'SPAN', 'STRIKE', 'STRONG', 'SUB', 'SUP', 'TIME', 'TT', 'U', 'WBR',
]);

/** Where an earlier message starts in a reply (Gmail, Outlook, Apple Mail, Thunderbird, Yahoo). */
const QUOTES = 'blockquote, .gmail_quote, .gmail_extra, .yahoo_quoted, .moz-cite-prefix, [type="cite"]';

/** Outlook and Thunderbird mark the start of the quoted thread: it and all after it go. */
const QUOTE_STARTS = '#appendonsend, #divRplyFwdMsg, #stopSpelling, #mail-editor-reference-message-container, #x_divRplyFwdMsg';

/** Letters to go on: less and the whole email (quotes too) is used. */
const MIN_LETTERS = 40;

/** Web and email addresses (printable ASCII, so text in other scripts next to them stays). */
const LINKS = /(?:https?:\/\/|www\.)[\x21-\x7e]+|[\x21-\x7e]*@[\x21-\x7e]+/gi;

/** Characters sent for detection. */
const MAX_DETECT_CHARS = 5000;

const hasLetters = (s: string) => /\p{L}/u.test(s);
const letterCount = (s: string) => (s.match(/\p{L}/gu) ?? []).length;
const collapse = (s: string) => s.replace(/\s+/g, ' ').trim();

/** The text to tell a message's language by: what the sender wrote, without the thread quoted under it. */
export function detectionText(body: MessageBody): string {
  let own: string;
  let full: string;
  if (body.html) {
    const doc = new DOMParser().parseFromString(body.html, 'text/html');
    doc.querySelectorAll('script, style, noscript, template, title').forEach(el => el.remove());
    full = collapse(doc.body?.textContent ?? '');
    doc.querySelectorAll(QUOTES).forEach(el => el.remove());
    for (const start of doc.querySelectorAll(QUOTE_STARTS)) {
      if (!start.isConnected) continue;
      while (start.nextSibling) start.nextSibling.remove();
      start.remove();
    }
    own = collapse(doc.body?.textContent ?? '');
  } else {
    const text = body.text ?? '';
    full = collapse(text);
    const cut = text.search(/^(-{3,} ?Original Message ?-{3,}|On .{4,200} wrote:|From: .+)$/im);
    own = collapse((cut === -1 ? text : text.slice(0, cut)).split('\n').filter(l => !l.startsWith('>')).join('\n'));
  }
  // Tracking links can outweigh the message; they're no language (the backend drops them too).
  const text = letterCount(own) >= MIN_LETTERS ? own : full;
  return text.replace(LINKS, ' ').slice(0, MAX_DETECT_CHARS);
}

// ── Translating a body ──────────────────────────────────────────────────────

/** Every node in it flows inline (text, links, bold ...), down to the bottom. */
function allInline(el: Element, memo: Map<Element, boolean>): boolean {
  const known = memo.get(el);
  if (known !== undefined) return known;
  let inline = true;
  for (const child of el.children) {
    if (SKIP.has(child.tagName) || !isInlineTag(child) || !allInline(child, memo)) {
      inline = false;
      break;
    }
  }
  memo.set(el, inline);
  return inline;
}

/** Outlook's `<o:p>` and other namespaced tags flow inline too. */
const isInlineTag = (el: Element) => INLINE.has(el.tagName) || el.tagName.includes(':');

function skipped(el: Element): boolean {
  return SKIP.has(el.tagName) || el.getAttribute('translate') === 'no' || el.classList.contains('notranslate');
}

/**
 * The units to translate: elements holding only inline content.  Text
 * running between blocks (`<td>Hello <b>you</b><table>…`) is wrapped in a
 * `<span>` to make it a unit of its own.
 */
function translationUnits(root: Element): Element[] {
  const doc = root.ownerDocument;
  const memo = new Map<Element, boolean>();
  const units: Element[] = [];

  const visit = (el: Element) => {
    if (skipped(el)) return;
    if (allInline(el, memo)) {
      if (hasLetters(el.textContent ?? '')) units.push(el);
      return;
    }
    let run: Node[] = [];
    const flush = () => {
      if (run.some(n => hasLetters(n.textContent ?? ''))) {
        const span = doc.createElement('span');
        run[0].parentNode!.insertBefore(span, run[0]);
        span.append(...run);
        units.push(span);
      }
      run = [];
    };
    for (const child of [...el.childNodes]) {
      const inline = child.nodeType === Node.TEXT_NODE
        || (child instanceof Element && isInlineTag(child) && !skipped(child) && allInline(child, memo));
      if (inline) {
        run.push(child);
      } else {
        flush();
        if (child instanceof Element) visit(child);
      }
    }
    flush();
  };

  visit(root);
  return units;
}

/** A plain-text body as HTML: paragraphs as blocks, its line breaks kept. */
function plainTextHtml(text: string): string {
  const escape = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  const paragraphs = text.trim().split(/\n[ \t]*\n/).map(p => {
    const lines = p.split('\n');
    // Hard-wrapped prose (every line but the last 60–80 characters): one line.
    const wrapped = lines.length > 1 && lines.slice(0, -1).every(l => l.length >= 60 && l.length <= 80);
    return '<div>' + (wrapped ? escape(lines.join(' ')) : lines.map(escape).join('<br>')) + '</div>';
  });
  return '<html><body style="font-family:system-ui;line-height:1.6;color:#1a1a1a">' + paragraphs.join('<br>') + '</body></html>';
}

/** Leading and trailing whitespace stay as they were (the engine drops them). */
const EDGES = /^(\s*)([\s\S]*?)(\s*)$/;

/**
 * The body translated, as HTML.  `translate` turns a list of HTML fragments
 * into the same list translated.
 */
export async function translateBody(
  body: MessageBody,
  translate: (fragments: string[]) => Promise<string[]>,
): Promise<MessageBody> {
  const source = body.html ? body.html : plainTextHtml(body.text ?? '');
  const doc = new DOMParser().parseFromString(source, 'text/html');
  const units = translationUnits(doc.body);
  const parts = units.map(el => EDGES.exec(el.innerHTML)!);
  const translated = await translate(parts.map(p => p[2]));
  units.forEach((el, i) => {
    const [, before, , after] = parts[i];
    el.innerHTML = before + (translated[i] ?? parts[i][2]) + after;
  });
  return { html: '<!DOCTYPE html>' + doc.documentElement.outerHTML, text: null };
}

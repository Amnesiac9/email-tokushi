// Preparing email HTML for display in a sandboxed frame (message viewer,
// quoted original under a reply, printing).
//
// Email is untrusted.  Three layers keep it inert:
//  1. `cleanEmail` parses it (DOMParser runs nothing) and removes scripts,
//     event handlers, embedded frames and objects, redirects and
//     `javascript:` URLs.
//  2. Each frame gets its own Content-Security-Policy: only Tokushi's scripts
//     (by nonce) run, nothing can be fetched or submitted, and remote images,
//     stylesheets and fonts load only when the user allows them.
//  3. The frame is sandboxed without same-origin access (EmailWebView).

import darkReaderScript from '$lib/dark-reader/inject.js?raw';
import { THEMES, type EmailDarkPalette } from '$lib/themes';

// ── Layout reset injected into every email ───────────────────────────────────
// Image and table caps are plain defaults (no !important) so an email's own
// sizing wins: logos are often `width:100%; max-width:48px`, and layouts
// `width:100%; max-width:600px`.  Heights are left alone (spacer images
// rely on their height attribute).  Layouts wider than the frame anyway
// (a fixed width, a wide table) shrink to fit (`FRAME_BRIDGE`), or scroll
// sideways at their original size.
//
// Room around the email: with the body's usual 8px margin its text lines
// up with the header above (20px in), with some air above and below.  On
// `html`, so an email's own body margin and background stay as they are.
const LAYOUT_RESET = [
  'html { padding: 8px 12px 16px !important; }',
  'html, body { max-width: 100% !important; }',
  'html { overflow-x: hidden !important; }',
  'html.__tokushi_original { overflow-x: auto !important; }',
  'body { user-select: text !important; -webkit-user-select: text !important; }',
  'img  { max-width: 100%; }',
  'a    { overflow-wrap: break-word; }',
  'pre, code { white-space: pre-wrap; word-break: break-word; }',
  'table { max-width: 100%; }',
].join('\n');

// ── Cleaning ─────────────────────────────────────────────────────────────────

/** Elements that run code, embed other documents, or navigate. */
const DROP_ELEMENTS = [
  'script', 'noscript', 'iframe', 'frame', 'frameset', 'object', 'embed', 'applet', 'portal',
  'base', 'meta[http-equiv]', 'link:not([rel~="stylesheet" i])',
  // SVG animation can set `href` to a javascript: URL.
  'set', 'animate', 'animateMotion', 'animateTransform',
].join(',');

/** Attributes holding URLs. */
const URL_ATTRS = ['href', 'src', 'action', 'formaction', 'xlink:href', 'background', 'poster', 'data', 'lowsrc', 'dynsrc'];

/** URLs that would run code or load a document. */
function dangerousUrl(value: string): boolean {
  // Browsers ignore whitespace and control characters inside the scheme.
  const v = value.replace(/[\u0000- \u007f-\u009f]+/g, '').toLowerCase();
  return v.startsWith('javascript:') || v.startsWith('vbscript:')
    || (v.startsWith('data:') && !v.startsWith('data:image/') && !v.startsWith('data:font/'));
}

/** The email parsed and stripped of anything that could run or navigate. */
function cleanEmail(raw: string): Document {
  const doc = new DOMParser().parseFromString(raw, 'text/html');
  doc.querySelectorAll(DROP_ELEMENTS).forEach(el => el.remove());
  for (const el of doc.querySelectorAll('*')) {
    for (const attr of [...el.attributes]) {
      const name = attr.name.toLowerCase();
      if (name.startsWith('on') || name === 'srcdoc' || name === 'formtarget'
          || (URL_ATTRS.includes(name) && dangerousUrl(attr.value))) {
        el.removeAttribute(attr.name);
      }
    }
  }
  return doc;
}

/** For tests and callers that only need clean markup. */
export function sanitizeEmailHtml(html: string): string {
  return cleanEmail(html).body.innerHTML;
}

const REMOTE_URL = /^\s*(https?:)?\/\//i;
const REMOTE_CSS = /url\(\s*['"]?\s*(https?:)?\/\//i;

/** A tracking pixel: a remote image too small (or hidden) to be content. */
function isPixel(img: Element): boolean {
  const size = (name: string) => {
    const attr = img.getAttribute(name);
    const fromStyle = new RegExp(`(^|;|\\s)${name}\\s*:\\s*([\\d.]+)px`, 'i').exec(img.getAttribute('style') ?? '')?.[2];
    const v = attr ?? fromStyle;
    return v != null && v.trim() !== '' ? parseFloat(v) : null;
  };
  const w = size('width');
  const h = size('height');
  const hidden = /display\s*:\s*none|visibility\s*:\s*hidden/i.test(img.getAttribute('style') ?? '');
  return hidden || (w !== null && w <= 3) || (h !== null && h <= 3);
}

/** CSS without its web fonts and imports (what's left that loads remotely is images). */
function cssImages(css: string): boolean {
  return REMOTE_CSS.test(css.replace(/@font-face\s*\{[^}]*\}/gi, '').replace(/@import[^;]*;?/gi, ''));
}

/**
 * What the email loads from the internet: `any` (images, CSS, fonts,
 * tracking pixels; all blocked unless allowed) and `images` (ones you'd
 * see, so blocking them is worth mentioning).
 */
function remoteContent(doc: Document): { any: boolean; images: boolean } {
  let any = false;
  let images = false;
  for (const el of doc.querySelectorAll('[src], [srcset], [background], [poster]')) {
    const remote = ['src', 'background', 'poster'].some(a => REMOTE_URL.test(el.getAttribute(a) ?? ''))
      || /(^|,)\s*(https?:)?\/\//i.test(el.getAttribute('srcset') ?? '');
    if (!remote) continue;
    any = true;
    if (!(el.tagName === 'IMG' && isPixel(el)) && el.tagName !== 'SCRIPT') images = true;
  }
  for (const el of doc.querySelectorAll('link[href]')) {
    if (REMOTE_URL.test(el.getAttribute('href') ?? '')) any = true;
  }
  for (const el of doc.querySelectorAll('[style]')) {
    const css = el.getAttribute('style') ?? '';
    if (REMOTE_CSS.test(css) || /@import/i.test(css)) any = true;
    if (cssImages(css)) images = true;
  }
  for (const el of doc.querySelectorAll('style')) {
    const css = el.textContent ?? '';
    if (REMOTE_CSS.test(css) || /@import/i.test(css)) any = true;
    if (cssImages(css)) images = true;
  }
  return { any, images };
}

// ── Light or dark ────────────────────────────────────────────────────────────

const SCHEME_QUERY = /\(\s*prefers-color-scheme\s*(?::\s*([a-z-]+)\s*)?\)/gi;

/**
 * Settle the email's own light / dark styles (`prefers-color-scheme`, and
 * pictures that come in both) on how it's shown here.  The webview would
 * answer with the system's theme, which the reading pane needn't follow.
 * Returns whether the email's styles have a dark version.
 */
function settleColorScheme(doc: Document, dark: boolean): boolean {
  let ownDark = false;
  const settle = (query: string) => query.replace(SCHEME_QUERY, (_match, scheme?: string) => {
    const wanted = scheme?.toLowerCase();
    // Always true, or never.
    return !wanted || wanted === (dark ? 'dark' : 'light') ? '(min-width: 0px)' : '(min-width: 999999px)';
  });
  for (const style of doc.querySelectorAll('style')) {
    const css = style.textContent ?? '';
    const settled = settle(css);
    if (settled === css) continue;
    if (/prefers-color-scheme\s*:\s*dark/i.test(css)) ownDark = true;
    style.textContent = settled;
  }
  for (const el of doc.querySelectorAll('[media]')) {
    el.setAttribute('media', settle(el.getAttribute('media') ?? ''));
  }
  return ownDark;
}

// ── What runs inside the frame (Tokushi's own scripts only) ─────────────────

// Runs inside every email (see EmailWebView):
//  - "ready" once the HTML is parsed, so the email shows before its images
//    finish loading;
//  - "hover" on pointer movement or wheel, so the app can give the frame
//    keyboard focus (WebKitGTK only scrolls a focused frame), even when the
//    frame appeared under a pointer that never "entered" it;
//  - app shortcuts (Delete, Esc, Ctrl+Z, Ctrl+F, Ctrl+P) pressed while it has focus;
//  - link clicks (the sandboxed frame can't navigate; the app opens them),
//    and the link under the pointer, so its real address can be shown;
//  - whether the email is wider than the frame.  It's shrunk to fit unless
//    the app asks for the original size (`tokushiOriginal`), which scrolls
//    sideways instead;
//  - find (`tokushiFind`: a query, or a step to the next / previous match):
//    matches are marked and the current one scrolled to, and the count goes
//    back (`tokushiFound`).
// Only real user input is passed on (`isTrusted`).
const FRAME_BRIDGE = `(function () {
  function post(m) { parent.postMessage(m, '*'); }
  document.addEventListener('DOMContentLoaded', function () {
    setTimeout(function () { post({ tokushiReady: true }); }, 0);
  });
  var last = 0;
  function hover() {
    var now = Date.now();
    if (now - last > 400) { last = now; post({ tokushiHover: true }); }
  }
  document.addEventListener('mousemove', hover, true);
  document.addEventListener('wheel', hover, { capture: true, passive: true });
  document.addEventListener('keydown', function (e) {
    if (!e.isTrusted) return;
    var k = (e.key || '').toLowerCase(), mod = e.ctrlKey || e.metaKey;
    var app = e.key === 'Delete' || e.key === 'Escape'
      || (mod && !e.altKey && k === 'p')
      || (mod && !e.shiftKey && !e.altKey && (k === 'z' || k === 'f' || k === ',' || k === '.'));
    if (!app) return;
    e.preventDefault();
    post({ tokushiKey: { key: e.key, ctrlKey: e.ctrlKey, metaKey: e.metaKey } });
  }, true);
  function anchor(e) {
    var a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
    if (!a || (a.getAttribute('href') || '').charAt(0) === '#') return null; // jumps within the email
    return a;
  }
  function link(e) {
    if (!e.isTrusted || (e.type === 'click' && e.button !== 0) || (e.type === 'auxclick' && e.button !== 1)) return;
    var a = anchor(e);
    if (!a) return;
    e.preventDefault();
    post({ tokushiLink: { href: a.href, text: (a.textContent || '').trim().slice(0, 300) } });
  }
  document.addEventListener('click', link, true);
  document.addEventListener('auxclick', link, true);
  var shown = null;
  document.addEventListener('mouseover', function (e) {
    var a = anchor(e);
    var href = a ? a.href : null;
    if (href !== shown) { shown = href; post({ tokushiLinkHover: href }); }
  }, true);
  document.addEventListener('mouseleave', function () {
    if (shown) { shown = null; post({ tokushiLinkHover: null }); }
  });
  var original = false, wide = false, queued = false;
  function fit() {
    queued = false;
    var root = document.documentElement, body = document.body;
    if (!body) return;
    // Measure at full size: the zoom lays the email out at its own width.
    body.style.removeProperty('zoom');
    root.classList.toggle('__tokushi_original', original);
    var over = root.scrollWidth > root.clientWidth + 2;
    if (over && !original) {
      // The frame's padding (LAYOUT_RESET) stays; only the email shrinks.
      // The scroll width counts the left padding, not the right.
      var css = getComputedStyle(root);
      var left = parseFloat(css.paddingLeft) || 0, right = parseFloat(css.paddingRight) || 0;
      body.style.setProperty('zoom', String((root.clientWidth - left - right) / (root.scrollWidth - left)), 'important');
    }
    if (over !== wide) { wide = over; post({ tokushiWide: wide }); }
  }
  function refit() {
    if (!queued) { queued = true; requestAnimationFrame(fit); }
  }
  document.addEventListener('DOMContentLoaded', fit);
  window.addEventListener('load', fit);
  window.addEventListener('resize', refit);
  // Find (the app's find bar): matches are wrapped in marks, the current
  // one scrolled to; the app is told how many there are and which is shown.
  var finds = [], findAt = -1;
  function found() { post({ tokushiFound: { count: finds.length, current: findAt + 1 } }); }
  function unfind() {
    var parents = [];
    for (var i = 0; i < finds.length; i++) {
      for (var j = 0; j < finds[i].length; j++) {
        var m = finds[i][j], p = m.parentNode;
        if (!p) continue;
        while (m.firstChild) p.insertBefore(m.firstChild, m);
        p.removeChild(m);
        parents.push(p);
      }
    }
    for (var k = 0; k < parents.length; k++) parents[k].normalize();
    finds = []; findAt = -1;
  }
  // Lower case, each run of spaces as one; map[i] is where out[i] came from.
  function fold(s, map) {
    var out = '', space = false;
    for (var i = 0; i < s.length; i++) {
      var c = s.charAt(i), code = s.charCodeAt(i);
      if (code <= 32 || code === 160) {
        if (space) continue;
        space = true; c = ' ';
      } else {
        space = false;
        var low = c.toLowerCase();
        if (low.length === 1) c = low;
      }
      out += c;
      if (map) map.push(i);
    }
    return out;
  }
  function wrap(node, from, to) {
    var hit = from > 0 ? node.splitText(from) : node;
    if (to - from < hit.nodeValue.length) hit.splitText(to - from);
    var mark = document.createElement('mark');
    mark.className = '__tokushi_find';
    hit.parentNode.insertBefore(mark, hit);
    mark.appendChild(hit);
    return mark;
  }
  function find(query) {
    unfind();
    var q = fold(query, null).replace(/^ | $/g, '');
    if (!q || !document.body) return found();
    if (!document.getElementById('__tokushi_find_style')) {
      var style = document.createElement('style');
      style.id = '__tokushi_find_style';
      style.textContent = 'mark.__tokushi_find { background: #ffe24d !important; color: #1a1a1a !important; border-radius: 2px; }'
        + ' mark.__tokushi_find.__tokushi_current { background: #ff9a3c !important; }';
      (document.head || document.documentElement).appendChild(style);
    }
    // The visible text, as one string.
    var nodes = [], starts = [], text = '';
    var walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, null);
    for (var n = walker.nextNode(); n; n = walker.nextNode()) {
      var el = n.parentNode;
      if (!el || el.nodeName === 'SCRIPT' || el.nodeName === 'STYLE' || !el.getClientRects().length) continue;
      nodes.push(n); starts.push(text.length); text += n.nodeValue;
    }
    var map = [], hay = fold(text, map), ranges = [];
    for (var at = hay.indexOf(q); at !== -1 && ranges.length < 1000; at = hay.indexOf(q, at + q.length)) {
      ranges.push([map[at], map[at + q.length - 1] + 1]);
    }
    // From the end, so the text nodes earlier matches are in keep their start.
    var ni = nodes.length - 1;
    for (var r = ranges.length - 1; r >= 0; r--) {
      var from = ranges[r][0], to = ranges[r][1], marks = [];
      while (ni > 0 && starts[ni] >= to) ni--;
      for (var x = ni; x >= 0; x--) {
        var start = starts[x], len = nodes[x].nodeValue.length;
        var a = Math.max(from, start) - start, b = Math.min(to, start + len) - start;
        if (a < b) marks.unshift(wrap(nodes[x], a, b));
        if (start <= from) break;
      }
      if (marks.length) finds.unshift(marks);
    }
    step(0);
  }
  function step(by) {
    if (!finds.length) return found();
    var was = findAt;
    findAt = was < 0 ? 0 : (was + by + finds.length) % finds.length;
    for (var i = 0; was >= 0 && i < finds[was].length; i++) finds[was][i].classList.remove('__tokushi_current');
    for (var j = 0; j < finds[findAt].length; j++) finds[findAt][j].classList.add('__tokushi_current');
    finds[findAt][0].scrollIntoView({ block: 'center', inline: 'nearest' });
    found();
  }
  window.addEventListener('message', function (e) {
    if (e.source !== parent || !e.data) return;
    if (typeof e.data.tokushiOriginal === 'boolean') {
      original = e.data.tokushiOriginal;
      fit();
    }
    var f = e.data.tokushiFind;
    if (f && typeof f.query === 'string') find(f.query);
    else if (f && (f.step === 1 || f.step === -1)) step(f.step);
  });
})();`;

/** Frame script that reports the document's height (frames sized to fit). */
export const HEIGHT_REPORTER = `(function () {
  function send() { parent.postMessage({ tokushiHeight: document.documentElement.scrollHeight }, '*'); }
  document.addEventListener('DOMContentLoaded', function () {
    send();
    if (window.ResizeObserver) new ResizeObserver(send).observe(document.body);
  });
  window.addEventListener('load', send);
})();`;

function nonce(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  return btoa(String.fromCharCode(...bytes));
}

/** The frame's policy: our scripts only, no network except allowed remote content. */
function contentPolicy(scriptNonce: string, remote: boolean): string {
  const web = remote ? ' https: http:' : '';
  return [
    "default-src 'none'",
    `script-src 'nonce-${scriptNonce}'`,
    `style-src 'unsafe-inline'${web}`,
    `img-src data: blob:${web}`,
    `font-src data:${web}`,
    `media-src${web || " 'none'"}`,
    "connect-src 'none'",
    "frame-src 'none'",
    "object-src 'none'",
    "form-action 'none'",
    "base-uri 'none'",
  ].join('; ');
}

export interface EmailFrameOptions {
  dark:           boolean;
  /** Load images, stylesheets and fonts from the internet. */
  remoteContent:  boolean;
  /** Another of Tokushi's scripts to run in the frame. */
  extraScript?:   string;
  /** Colours for `dark` (the colour theme's); default: the original palette. */
  palette?:       EmailDarkPalette;
}

/** The document as HTML, keeping standards / quirks mode as the email had it. */
function serialize(doc: Document): string {
  const doctype = doc.doctype ? new XMLSerializer().serializeToString(doc.doctype) : '';
  return doctype + doc.documentElement.outerHTML;
}

/** A frame document: cleaned email, policy, theme, and Tokushi's scripts. */
function frameDocument(doc: Document, opts: EmailFrameOptions): string {
  const n = nonce();
  const ownDark = settleColorScheme(doc, opts.dark);
  const head = doc.head;
  const add = (html: string) => head.insertAdjacentHTML('beforeend', html);
  const first = doc.createElement('meta');
  first.setAttribute('http-equiv', 'Content-Security-Policy');
  first.setAttribute('content', contentPolicy(n, opts.remoteContent));
  head.prepend(first);
  const script = (id: string, code: string) => {
    const s = doc.createElement('script');
    s.id = id;
    s.setAttribute('nonce', n);
    s.textContent = code;
    head.appendChild(s);
  };
  if (opts.dark) {
    const p = opts.palette ?? THEMES[0].dark;
    add('<meta name="color-scheme" content="dark">');
    add(`<style id="__tokushi_reset">${LAYOUT_RESET}</style>`);
    add(`<style id="__tokushi_dark_base">html, body { background: ${p.bg} !important; color: ${p.fg} !important; }</style>`);
    script('__tokushi_theme', `window.__tokushiTheme = ${JSON.stringify(p)}; window.__tokushiOwnDark = ${ownDark};`);
    script('__tokushi_dark_reader', darkReaderScript);
  } else {
    add('<meta name="color-scheme" content="light only">');
    add(`<style id="__tokushi_reset">:root { color-scheme: light !important; }\n${LAYOUT_RESET}</style>`);
  }
  script('__tokushi_bridge', FRAME_BRIDGE);
  if (opts.extraScript) script('__tokushi_extra', opts.extraScript);
  return serialize(doc);
}

export function applyCidMap(html: string, images: Record<string, string>): string {
  if (Object.keys(images).length === 0) return html;
  return html.replace(/\bcid:([^\s"')\]>]+)/gi, (_match, id) => {
    return images[id.toLowerCase()] ?? _match;
  });
}

export interface EmailFrame {
  html:         string;
  /** It refers to remote images / CSS / fonts / pixels (blocked unless allowed). */
  hasRemote:    boolean;
  /** It has remote images you'd see (not just fonts, stylesheets or pixels). */
  remoteImages: boolean;
}

function textDocument(text: string): string {
  const trimmed = text.trim();
  if (!trimmed) {
    return '<html><body style="font-family:system-ui;color:#888;font-size:14px">(No content)</body></html>';
  }
  const escaped = trimmed.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/\n/g, '<br>');
  return '<html><body style="font-family:system-ui;line-height:1.6;color:#1a1a1a">' + escaped + '</body></html>';
}

type Body = { html?: string | null; text?: string | null };

/** The body's HTML with its inline images, or its plain text as HTML. */
function bodyHtml(body: Body, images: Record<string, string>): string | null {
  if (body.html != null && body.html.length > 0) return applyCidMap(body.html, images);
  return body.text != null ? textDocument(body.text) : null;
}

/** An email body (HTML, or plain text) as a full, safe document for a frame. */
export function emailDocument(body: Body, images: Record<string, string>, opts: EmailFrameOptions): EmailFrame | null {
  const raw = bodyHtml(body, images);
  if (raw === null) return null;
  const doc = cleanEmail(raw);
  const remote = remoteContent(doc);
  return { hasRemote: remote.any, remoteImages: remote.images, html: frameDocument(doc, opts) };
}

// ── Printing ─────────────────────────────────────────────────────────────────

// Nothing may be cut off at the frame's or the first page's edge: an email
// wider than the paper is scaled down by the print engine.
const PRINT_RESET = [
  ':root { color-scheme: light !important; }',
  'html { padding: 0 !important; }',
  'html, body { min-height: 0 !important; max-height: none !important; overflow: visible !important; }',
  // White, or the body's background would fill the whole sheet.
  'html { height: auto !important; background: #fff !important; }',
  // Not `auto`: in quirks mode that makes the body a page tall, which
  // pushes it to a page after the header (a flex body adds a blank one).
  'body { display: block !important; height: fit-content !important; }',
  'img { max-width: 100%; break-inside: avoid; }',
  'a { overflow-wrap: break-word; }',
  'pre, code { white-space: pre-wrap; word-break: break-word; }',
  'table { max-width: 100%; }',
].join('\n');

const PRINT_HEADER_CSS = `
  header { margin: 0 8px 8px; padding-bottom: 10px; border-bottom: 1px solid #999;
    font: 10pt/1.45 system-ui, sans-serif; color: #000; }
  h1 { margin: 0 0 8px; font-size: 15pt; line-height: 1.25; }
  div { display: flex; }
  b { flex: 0 0 90px; font-weight: 600; }
  span, h1 { min-width: 0; overflow-wrap: anywhere; }
`;

// Puts the header out of reach of the email's styles (a shadow root, above
// the body), then prints once images and styles are in.  Ones that take too
// long are left out.
const PRINT_SCRIPT = `(function () {
  var done = false;
  function print() {
    if (done) return;
    done = true;
    window.print();
  }
  document.addEventListener('DOMContentLoaded', function () {
    var host = document.body.firstElementChild;
    var root = host.attachShadow({ mode: 'open' });
    while (host.firstChild) root.appendChild(host.firstChild);
    document.documentElement.insertBefore(host, document.body);
  });
  window.addEventListener('load', function () { setTimeout(print, 0); });
  setTimeout(function () {
    if (done) return;
    window.stop();
    print();
  }, 10000);
})();`;

export interface PrintHeader {
  subject: string;
  /** Label and value; rows without a value are left out. */
  rows:    [label: string, value: string][];
}

/** An email to print: its header, then its content in its light colours.  The document prints itself. */
export function printDocument(body: Body, images: Record<string, string>, header: PrintHeader, remote: boolean): string {
  const doc = cleanEmail(bodyHtml(body, images) ?? textDocument(''));
  settleColorScheme(doc, false);
  // Images below the frame's edge would otherwise never load.
  doc.querySelectorAll('[loading]').forEach(el => el.removeAttribute('loading'));
  const make = (tag: string, text = '') => {
    const el = doc.createElement(tag);
    el.textContent = text;
    return el;
  };

  const host = make('div');
  host.setAttribute('style', 'all: initial !important; display: block !important; background: #fff !important');
  const top = make('header');
  top.append(make('h1', header.subject));
  for (const [label, value] of header.rows) {
    if (!value) continue;
    const row = make('div');
    row.append(make('b', label), make('span', value));
    top.append(row);
  }
  host.append(make('style', PRINT_HEADER_CSS), top);
  doc.body.prepend(host);

  // The print job's name, and the suggested name when saving as PDF.
  doc.title = header.subject;
  const n = nonce();
  const policy = make('meta');
  policy.setAttribute('http-equiv', 'Content-Security-Policy');
  policy.setAttribute('content', contentPolicy(n, remote));
  doc.head.prepend(policy);
  const script = make('script', PRINT_SCRIPT);
  script.setAttribute('nonce', n);
  doc.head.append(make('style', PRINT_RESET), script);
  return serialize(doc);
}

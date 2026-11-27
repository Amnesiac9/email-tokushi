// Text colours that work for every recipient.
//
// Mail is read on white far more than on dark, and dark-mode clients
// (Outlook, Gmail, Apple Mail) adapt colours written for white.  Colours
// written for a dark background break both: near-white text vanishes on
// white, and Outlook's dark mode, assuming it was meant for white, turns it
// dark.  That happens when HTML is copied out of a dark-mode view (as a
// signature often is), which bakes in the adapted colours.
//
// So outgoing HTML drops neutral text colours (black, white, greys at the
// ends: the reader's default text colour is the right one) and darkens pale
// tints back to colours that read on white.  Clients adapt them in dark mode.

interface Hsl { h: number; s: number; l: number }

const NAMED: Record<string, [number, number, number]> = {
  black: [0, 0, 0], white: [255, 255, 255], windowtext: [0, 0, 0], gray: [128, 128, 128], grey: [128, 128, 128],
};

function parseColor(value: string): [number, number, number] | null {
  const v = value.trim().toLowerCase();
  if (NAMED[v]) return NAMED[v];
  const hex = v.match(/^#([0-9a-f]{3}|[0-9a-f]{6})$/);
  if (hex) {
    const h = hex[1].length === 3 ? [...hex[1]].map(c => c + c).join('') : hex[1];
    return [0, 2, 4].map(i => parseInt(h.slice(i, i + 2), 16)) as [number, number, number];
  }
  const rgb = v.match(/^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)(?:[\s,/]+([\d.]+%?))?\s*\)$/);
  if (rgb) return [Number(rgb[1]), Number(rgb[2]), Number(rgb[3])];
  return null;
}

function toHsl([r, g, b]: [number, number, number]): Hsl {
  const [rn, gn, bn] = [r / 255, g / 255, b / 255];
  const max = Math.max(rn, gn, bn);
  const min = Math.min(rn, gn, bn);
  const l = (max + min) / 2;
  if (max === min) return { h: 0, s: 0, l };
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  const h = max === rn ? ((gn - bn) / d + (gn < bn ? 6 : 0)) : max === gn ? (bn - rn) / d + 2 : (rn - gn) / d + 4;
  return { h: h * 60, s, l };
}

function hslCss({ h, s, l }: Hsl): string {
  return `hsl(${Math.round(h)}, ${Math.round(s * 100)}%, ${Math.round(l * 100)}%)`;
}

/**
 * What to do with a text colour: `null` drops it (use the default),
 * otherwise the colour to write.
 */
export function readableTextColor(value: string): string | null {
  const rgb = parseColor(value);
  if (!rgb) return value;
  const hsl = toHsl(rgb);
  // Black, white and light/dark greys: the reader's default colour.
  if (hsl.s < 0.15 && (hsl.l < 0.3 || hsl.l > 0.7)) return null;
  // A pale tint (a colour lightened for a dark background): darken it back.
  if (hsl.s >= 0.15 && hsl.l > 0.72) return hslCss({ ...hsl, l: 0.42 });
  return value;
}

/** Drop backgrounds that only make sense on one theme (greys, white, black). */
function keepBackground(value: string): boolean {
  const rgb = parseColor(value);
  if (!rgb) return true;
  return toHsl(rgb).s >= 0.15;
}

/** Make text and background colours in `html` work on light and dark readers. */
export function normalizeEmailColors(html: string): string {
  if (!/color|bgcolor/i.test(html)) return html;
  const doc = new DOMParser().parseFromString(`<body>${html}</body>`, 'text/html');
  for (const el of doc.body.querySelectorAll<HTMLElement>('[style], font[color], [bgcolor]')) {
    const color = el.style.getPropertyValue('color');
    if (color) {
      const next = readableTextColor(color);
      if (next === null) el.style.removeProperty('color');
      else el.style.setProperty('color', next); // also drops `!important`
    }
    const bg = el.style.getPropertyValue('background-color');
    if (bg && !keepBackground(bg)) el.style.removeProperty('background-color');
    if (el.getAttribute('style') === '') el.removeAttribute('style');

    const fontColor = el.tagName === 'FONT' ? el.getAttribute('color') : null;
    if (fontColor) {
      const next = readableTextColor(fontColor);
      if (next === null) el.removeAttribute('color');
      else el.setAttribute('color', next);
    }
    const bgAttr = el.getAttribute('bgcolor');
    if (bgAttr && !keepBackground(bgAttr)) el.removeAttribute('bgcolor');
  }
  return doc.body.innerHTML;
}

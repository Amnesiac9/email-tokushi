// Shows an email on the app's dark background, the way Outlook on the web
// does: a colour is changed only when it wouldn't be readable there, and then
// only its lightness, in CIELAB, so a blue stays as blue as it was.
//
//  - Text is compared with the dark background, and moves to the light side
//    when its contrast is under 4.5.
//  - A background is compared with the text on it, and moves to the dark side
//    when that would be hard to read (white becomes the app's background).
//  - Everything that already works on dark is left alone: an email's own
//    dark styles (emailHtml.ts turns them on), buttons, coloured bars.
//
// The colours compared are the ones in effect (computed), never the `style`
// attribute's: an email's dark styles override that one.
(function () {
  'use strict';

  // Colours of the app's colour theme (set by emailHtml.ts before this runs),
  // and whether the email has dark styles of its own.
  const theme = window.__tokushiTheme || { bg: '#1a1c1e', fg: '#e8e3dc', link: '#c8a882', visited: '#b89468' };
  const ownDarkStyles = window.__tokushiOwnDark === true;

  // Inject a baseline dark style immediately: prevents any flash.  Links get
  // the theme's colour unless the email says otherwise (`:where` loses to
  // any rule of its own).
  const baseStyle = document.createElement('style');
  baseStyle.id = '__tokushi_dark';
  baseStyle.textContent = `
    :root { color-scheme: dark !important; }
    html, body {
      background: ${theme.bg} !important;
      color: ${theme.fg} !important;
    }
    :where(a[href]) { color: ${theme.link}; }
    :where(a[href]:visited) { color: ${theme.visited}; }
  `;
  (document.head || document.documentElement).prepend(baseStyle);

  // ── Colours ────────────────────────────────────────────────────────
  // `rgb` is [r, g, b], 0 to 255; `lab` is [L, a, b] (D65), L 0 to 100.

  /** A computed colour as { rgb, alpha }, or null (none, or a format not handled). */
  function parse(color) {
    let m = /^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)(?:[\s,/]+([\d.]+))?\s*\)$/.exec(color);
    let scale = 1;
    if (!m) {
      m = /^color\(srgb\s+([\d.]+)\s+([\d.]+)\s+([\d.]+)(?:\s*\/\s*([\d.]+))?\s*\)$/.exec(color);
      scale = 255;
    }
    if (!m) return null;
    const alpha = m[4] === undefined ? 1 : Number(m[4]);
    return alpha > 0 ? { rgb: [m[1], m[2], m[3]].map(v => Number(v) * scale), alpha } : null;
  }

  const parseHex = hex => [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16));

  const toLinear = v => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  const fromLinear = v => 255 * (v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055);

  function toLab(rgb) {
    const [r, g, b] = rgb.map(toLinear);
    const f = t => t > 216 / 24389 ? Math.cbrt(t) : (t * 24389 / 27 + 16) / 116;
    const x = f((0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047);
    const y = f(0.2126729 * r + 0.7151522 * g + 0.0721750 * b);
    const z = f((0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883);
    return [116 * y - 16, 500 * (x - y), 200 * (y - z)];
  }

  function fromLab([l, a, b]) {
    const f = t => t > 6 / 29 ? t ** 3 : (116 * t - 16) * 27 / 24389;
    const fy = (l + 16) / 116;
    const x = 0.95047 * f(fy + a / 500), y = f(fy), z = 1.08883 * f(fy - b / 200);
    return [
      3.2404542 * x - 1.5371385 * y - 0.4985314 * z,
      -0.9692660 * x + 1.8760108 * y + 0.0415560 * z,
      0.0556434 * x - 0.2040259 * y + 1.0572252 * z,
    ].map(v => Math.round(Math.min(255, Math.max(0, fromLinear(Math.max(0, v))))));
  }

  /** WCAG contrast ratio. */
  function contrast(a, b) {
    const [x, y] = [a, b].map(rgb => {
      const [r, g, bl] = rgb.map(toLinear);
      return 0.2126 * r + 0.7152 * g + 0.0722 * bl + 0.05;
    });
    return Math.max(x, y) / Math.min(x, y);
  }

  const css = (rgb, alpha) => alpha < 1 ? `rgba(${rgb.join(', ')}, ${alpha})` : `rgb(${rgb.join(', ')})`;

  // ── Light to dark ──────────────────────────────────────────────────

  const READABLE = 4.5;
  const WHITE = [255, 255, 255];
  const bg = parseHex(theme.bg);
  const fg = parseHex(theme.fg);
  const bgLab = toLab(bg);
  const fgLab = toLab(fg);
  /** Halfway between the background and white: what parts "light" from "dark". */
  const middle = (bgLab[0] + 100) / 2;
  /** Where backgrounds end and text starts. */
  const darkEnd = 50;
  const lightStart = 50 + bgLab[0];

  // A lightness squeezed above the background's, as far from the middle as it was.
  const squeeze = l => bgLab[0] + l * (100 - bgLab[0]) / 100;
  const fromMiddle = l => Math.abs(squeeze(l) - middle) / (100 - middle);

  /** As light as needed for text: black becomes the theme's text colour, the lightest it gets. */
  function lighten(rgb) {
    const [l, a, b] = toLab(rgb);
    const t = fromMiddle(l);
    return fromLab([Math.min(fgLab[0], lightStart + t * (100 - lightStart)), a + t * fgLab[1], b + t * fgLab[2]]);
  }

  /** As dark as needed behind text: white becomes the theme's background. */
  function darken(rgb) {
    const [l, a, b] = toLab(rgb);
    const t = fromMiddle(l);
    return fromLab([darkEnd - t * (darkEnd - bgLab[0]), a + t * bgLab[1], b + t * bgLab[2]]);
  }

  /** The colour seen when it's (partly) see-through, over the background. */
  const over = ({ rgb, alpha }) => rgb.map((v, i) => v * alpha + bg[i] * (1 - alpha));

  /** A light grey or faint tint, as the lines between rows and cards are. */
  function isPale(rgb) {
    const [l, a, b] = toLab(rgb);
    return l > 75 && Math.hypot(a, b) < 25;
  }

  // ── Elements ───────────────────────────────────────────────────────

  const SKIP = new Set(['SCRIPT', 'STYLE', 'LINK', 'META', 'HEAD', 'TITLE']);
  const SIDES = ['top', 'right', 'bottom', 'left'];
  const processed = new WeakSet();

  /** What to change on an element: [property, value] pairs. */
  function changes(el) {
    const cs = window.getComputedStyle(el);
    const out = [];

    let text = parse(cs.color);
    if (text && contrast(text.rgb, bg) < READABLE) {
      text = { rgb: lighten(text.rgb), alpha: text.alpha };
      out.push(['color', css(text.rgb, text.alpha)]);
    }

    const back = parse(cs.backgroundColor);
    if (back) {
      // The theme's own text colour is a softened white: a button that
      // works with white text keeps its colour.
      const on = !text || text.rgb.every((v, i) => v === fg[i]) ? WHITE : text.rgb;
      if (contrast(over(back), on) < READABLE) out.push(['background-color', css(darken(back.rgb), back.alpha)]);
    }

    // Lines between rows stay as quiet as they were on white.  Coloured ones
    // keep their colour, and ones in the text's colour follow it.
    if (!ownDarkStyles) {
      for (const side of SIDES) {
        const value = cs.getPropertyValue(`border-${side}-color`);
        const line = parse(value);
        if (!line || !parseFloat(cs.getPropertyValue(`border-${side}-width`))) continue;
        if (value === cs.color) out.push([`border-${side}-color`, css(text.rgb, text.alpha)]);
        else if (isPale(over(line))) out.push([`border-${side}-color`, css(darken(line.rgb), line.alpha)]);
        else if (toLab(line.rgb)[0] < bgLab[0]) out.push([`border-${side}-color`, css(lighten(line.rgb), line.alpha)]);
      }
    }
    return out;
  }

  // All colours are read before any is changed: changing one changes what
  // the elements inside it inherit.
  function darkMode(elements) {
    const todo = [];
    for (const el of elements) {
      // Find's marks keep their own colours.
      if (processed.has(el) || SKIP.has(el.tagName) || !el.style || el.classList.contains('__tokushi_find')) continue;
      processed.add(el);
      const change = changes(el);
      if (change.length) todo.push([el, change]);
    }
    for (const [el, change] of todo) {
      for (const [property, value] of change) el.style.setProperty(property, value, 'important');
    }
  }

  // ── Initialise ─────────────────────────────────────────────────────

  function init() {
    document.documentElement.style.setProperty('background', theme.bg, 'important');
    if (!document.body) return;
    document.body.style.setProperty('background', theme.bg, 'important');
    document.body.style.setProperty('color', theme.fg, 'important');
    darkMode(document.body.querySelectorAll('*'));

    // Elements added later.
    new MutationObserver((mutations) => {
      for (const { addedNodes } of mutations) {
        for (const node of addedNodes) {
          if (node.nodeType === Node.ELEMENT_NODE) darkMode([node, ...node.querySelectorAll('*')]);
        }
      }
    }).observe(document.body, { childList: true, subtree: true });
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();

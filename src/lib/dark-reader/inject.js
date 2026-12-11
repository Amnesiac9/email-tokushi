(function () {
  'use strict';

  // Colours of the app's colour theme (set by emailHtml.ts before this runs).
  const theme = window.__tokushiTheme || { bg: '#1a1c1e', fg: '#e8e3dc', link: '#c8a882', visited: '#b89468' };

  // Inject a baseline dark style immediately — prevents any flash
  const baseStyle = document.createElement('style');
  baseStyle.id = '__tokushi_dark';
  baseStyle.textContent = `
    :root { color-scheme: dark !important; }
    html, body {
      background: ${theme.bg} !important;
      color: ${theme.fg} !important;
    }
    * { border-color: rgba(255,255,255,0.08) !important; }
    a { color: ${theme.link} !important; }
    a:visited { color: ${theme.visited} !important; }
  `;
  (document.head || document.documentElement).prepend(baseStyle);

  // ── Color helpers ──────────────────────────────────────────────────

  function parseRgb(color) {
    const m = color.match(/rgba?\((\d+),\s*(\d+),\s*(\d+)/);
    if (!m) return null;
    return [parseInt(m[1]), parseInt(m[2]), parseInt(m[3])];
  }

  function rgbToHsl(r, g, b) {
    r /= 255; g /= 255; b /= 255;
    const max = Math.max(r, g, b), min = Math.min(r, g, b);
    let h = 0, s = 0;
    const l = (max + min) / 2;
    if (max !== min) {
      const d = max - min;
      s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
      switch (max) {
        case r: h = ((g - b) / d + (g < b ? 6 : 0)) / 6; break;
        case g: h = ((b - r) / d + 2) / 6; break;
        case b: h = ((r - g) / d + 4) / 6; break;
      }
    }
    return [h * 360, s * 100, l * 100];
  }

  function hslToRgb(h, s, l) {
    h /= 360; s /= 100; l /= 100;
    let r, g, b;
    if (s === 0) {
      r = g = b = l;
    } else {
      const hue2rgb = (p, q, t) => {
        if (t < 0) t += 1;
        if (t > 1) t -= 1;
        if (t < 1/6) return p + (q - p) * 6 * t;
        if (t < 1/2) return q;
        if (t < 2/3) return p + (q - p) * (2/3 - t) * 6;
        return p;
      };
      const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
      const p = 2 * l - q;
      r = hue2rgb(p, q, h + 1/3);
      g = hue2rgb(p, q, h);
      b = hue2rgb(p, q, h - 1/3);
    }
    return [Math.round(r * 255), Math.round(g * 255), Math.round(b * 255)];
  }

  // ── Core color rewriter ────────────────────────────────────────────

  function rewriteColor(colorStr, isBackground) {
    if (!colorStr || colorStr === 'transparent' || colorStr === 'rgba(0, 0, 0, 0)') return null;
    const rgb = parseRgb(colorStr);
    if (!rgb) return null;

    let [h, s, l] = rgbToHsl(rgb[0], rgb[1], rgb[2]);

    if (isBackground) {
      if (l > 45) {
        // Light background → map into dark range [10–22], preserve hue for brand colors
        const darkL = 10 + (100 - l) * 0.12;
        // Desaturate slightly to avoid garish brand colors on dark bg
        s = Math.min(s, 60);
        const [r, g, b] = hslToRgb(h, s, darkL);
        return `rgb(${r},${g},${b})`;
      }
    } else {
      if (l < 55) {
        // Dark text → map into readable light range [82–94]
        const lightL = 82 + (55 - l) * 0.22;
        s = Math.min(s, 65);
        const [r, g, b] = hslToRgb(h, s, lightL);
        return `rgb(${r},${g},${b})`;
      }
    }
    return null;
  }

  // ── Element processor ──────────────────────────────────────────────

  const processed = new WeakSet();

  function processElement(el) {
    // Find's marks keep their own colours.
    if (processed.has(el) || el.id === '__tokushi_dark' || el.classList.contains('__tokushi_find')) return;
    processed.add(el);

    // Skip script/style/meta nodes
    const tag = el.tagName;
    if (!tag || ['SCRIPT', 'STYLE', 'LINK', 'META', 'HEAD'].includes(tag)) return;

    const cs = window.getComputedStyle(el);

    const bg = cs.backgroundColor;
    const darkBg = rewriteColor(bg, true);
    if (darkBg) el.style.setProperty('background-color', darkBg, 'important');

    const fg = cs.color;
    const lightFg = rewriteColor(fg, false);
    if (lightFg) el.style.setProperty('color', lightFg, 'important');

    // Table cells and divs with explicit white/near-white backgrounds
    if (tag === 'TD' || tag === 'TH' || tag === 'TABLE') {
      const bgAttr = el.getAttribute('bgcolor');
      if (bgAttr) {
        el.style.setProperty('background-color', '#1e2022', 'important');
      }
    }

    // Force white inline style backgrounds to dark
    if (el.style.backgroundColor) {
      const inlineDark = rewriteColor(el.style.backgroundColor, true);
      if (inlineDark) el.style.setProperty('background-color', inlineDark, 'important');
    }
    if (el.style.color) {
      const inlineLight = rewriteColor(el.style.color, false);
      if (inlineLight) el.style.setProperty('color', inlineLight, 'important');
    }
  }

  // ── DOM walker ─────────────────────────────────────────────────────

  function applyDarkMode(root) {
    // Force document-level background
    document.documentElement.style.setProperty('background', theme.bg, 'important');
    if (document.body) {
      document.body.style.setProperty('background', theme.bg, 'important');
      document.body.style.setProperty('color', theme.fg, 'important');
    }

    const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT);
    let node = walker.nextNode();
    while (node) {
      processElement(node);
      node = walker.nextNode();
    }
  }

  // ── Initialise ─────────────────────────────────────────────────────

  function init() {
    applyDarkMode(document.documentElement);

    // Watch for dynamic content (lazy-loaded email sections, images)
    const observer = new MutationObserver((mutations) => {
      for (const mut of mutations) {
        for (const node of mut.addedNodes) {
          if (node.nodeType === Node.ELEMENT_NODE) {
            processElement(node);
            node.querySelectorAll('*').forEach(processElement);
          }
        }
        // Also catch attribute mutations that re-apply inline styles
        if (mut.type === 'attributes' && mut.target.nodeType === Node.ELEMENT_NODE) {
          const el = mut.target;
          processed.delete(el); // allow re-processing
          processElement(el);
        }
      }
    });

    if (document.body) {
      observer.observe(document.body, {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: ['style', 'bgcolor', 'color'],
      });
    }
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();

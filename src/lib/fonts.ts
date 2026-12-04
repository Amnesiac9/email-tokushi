// The font box in the editors' toolbars (compose and signatures).

export interface FontChoice {
  /** CSS `font-family` (empty: the default font). */
  value: string;
  label: string;
}

export const FONTS: FontChoice[] = [
  { value: '',                           label: 'Default'         },
  { value: 'Arial, sans-serif',          label: 'Arial'           },
  { value: 'Georgia, serif',             label: 'Georgia'         },
  { value: "'Courier New', monospace",   label: 'Courier New'     },
  { value: "'Times New Roman', serif",   label: 'Times New Roman' },
  { value: "'Trebuchet MS', sans-serif", label: 'Trebuchet MS'    },
];

/** A `font-family` list's first family, unquoted: `"Courier New", monospace` → `Courier New`. */
function firstFamily(css: string): string {
  return (css.split(',')[0] ?? '').trim().replace(/^(['"])(.*)\1$/, '$2');
}

/**
 * The font box for text in `current` (its `font-family`): the choice to
 * show, and the choices.  Text keeps its font as the browser writes it
 * (`"Courier New", monospace` once saved and loaded again), so a choice
 * matches by its first family's name.  A font that isn't one of them (from
 * pasted text or a received draft) is added by name, so the box never
 * shows blank.
 */
export function fontChoices(current: string): { value: string; options: FontChoice[] } {
  if (!current.trim()) return { value: '', options: FONTS };
  const name = firstFamily(current).toLowerCase();
  const known = FONTS.find(f => f.value && firstFamily(f.value).toLowerCase() === name);
  if (known) return { value: known.value, options: FONTS };
  return { value: current, options: [...FONTS, { value: current, label: firstFamily(current) }] };
}

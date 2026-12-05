// Tag colours: Outlook's 25 category colours, so a tag looks the same here
// as in Outlook.  For Outlook accounts the backend saves them as Outlook's
// presets (`CATEGORY_PRESETS` in crates/graph/src/model.rs, in this order:
// keep the two in step).  Accounts whose tags are only local can also take
// any colour.

export interface TagColor {
  name:  string;
  color: string;
}

export const TAG_COLORS: TagColor[] = [
  { name: 'Red',         color: '#dc626d' },
  { name: 'Orange',      color: '#e8825d' },
  { name: 'Peach',       color: '#ffcd8f' },
  { name: 'Yellow',      color: '#fdee65' },
  { name: 'Light green', color: '#52ce90' },
  { name: 'Light teal',  color: '#57d2da' },
  { name: 'Lime green',  color: '#b6d767' },
  { name: 'Blue',        color: '#5ca9e5' },
  { name: 'Lavender',    color: '#b1aaeb' },
  { name: 'Magenta',     color: '#ee5fb7' },
  { name: 'Light gray',  color: '#c5ced1' },
  { name: 'Steel',       color: '#4497a9' },
  { name: 'Warm gray',   color: '#c3c5bb' },
  { name: 'Gray',        color: '#9fadb1' },
  { name: 'Dark gray',   color: '#8f8f8f' },
  { name: 'Dark red',    color: '#ac4e5e' },
  { name: 'Dark orange', color: '#df8e64' },
  { name: 'Brown',       color: '#bc8f6f' },
  { name: 'Gold',        color: '#dac257' },
  { name: 'Dark green',  color: '#4ca64c' },
  { name: 'Teal',        color: '#4bb4b7' },
  { name: 'Green',       color: '#85b44c' },
  { name: 'Navy blue',   color: '#4179a3' },
  { name: 'Dark purple', color: '#a589cb' },
  { name: 'Dark pink',   color: '#c34e98' },
];

/** A new tag's colour when none is chosen. */
export const DEFAULT_TAG_COLOR = '#5ca9e5';

/** Colours handed out in turn to tags that arrive without one: distinct ones first. */
export const AUTO_TAG_COLORS = [
  '#5ca9e5', '#52ce90', '#e8825d', '#a589cb', '#57d2da', '#dc626d', '#dac257', '#ee5fb7', '#85b44c', '#4497a9',
];

/** The colour's name in Outlook's palette, or null for another colour. */
export function tagColorName(color: string): string | null {
  const c = color.toLowerCase();
  return TAG_COLORS.find(t => t.color === c)?.name ?? null;
}

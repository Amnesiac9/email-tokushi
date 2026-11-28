// Colour themes (tints).  Light / dark is a separate setting; each tint has
// both, defined in app.css as `:root[data-tint="…"]` (dark) and
// `:root[data-theme="light"][data-tint="…"]`.  Washi is the original palette
// (no data-tint).  The tints follow the Foundry app's palettes.

export type ColorTheme = 'washi' | 'eucalyptus' | 'fern' | 'graphite' | 'ember' | 'mars' | 'dusk' | 'cobalt';

export interface ThemeOption {
  id:     ColorTheme;
  label:  string;
  /** Two-stop swatch for the picker. */
  swatch: [string, string];
  /** Colours for emails shown dark (the frame's background, text and links). */
  dark:   EmailDarkPalette;
}

export interface EmailDarkPalette {
  bg:      string;
  fg:      string;
  link:    string;
  visited: string;
}

export const THEMES: ThemeOption[] = [
  { id: 'washi', label: 'Washi', swatch: ['#8f6a3e', '#c8a882'], dark: { bg: '#1a1c1e', fg: '#e8e3dc', link: '#c8a882', visited: '#b89468' } },
  { id: 'eucalyptus', label: 'Eucalyptus', swatch: ['#2d8b61', '#53b486'], dark: { bg: '#14201a', fg: '#e8efea', link: '#4eb38a', visited: '#408e6e' } },
  { id: 'fern', label: 'Fern', swatch: ['#5f853d', '#83ad60'], dark: { bg: '#1b1e15', fg: '#ebeee8', link: '#82ac60', visited: '#68884d' } },
  { id: 'graphite', label: 'Graphite', swatch: ['#7c6a3f', '#9c8754'], dark: { bg: '#1d1d1b', fg: '#ededeb', link: '#c9b888', visited: '#9e916d' } },
  { id: 'ember', label: 'Ember', swatch: ['#bf641d', '#de8544'], dark: { bg: '#181e24', fg: '#e9edf1', link: '#d8864d', visited: '#a86c43' } },
  { id: 'mars', label: 'Mars', swatch: ['#b15c49', '#de8267'], dark: { bg: '#241b17', fg: '#f2ebe9', link: '#dc8167', visited: '#ae6853' } },
  { id: 'dusk', label: 'Dusk', swatch: ['#7a69b9', '#a08fe6'], dark: { bg: '#1d1b2a', fg: '#ecebf6', link: '#9f8ee3', visited: '#7e71b5' } },
  { id: 'cobalt', label: 'Cobalt', swatch: ['#3b5ce0', '#5f82f5'], dark: { bg: '#131c33', fg: '#e7eaf5', link: '#6f8df5', visited: '#5871c4' } },
];

export const DEFAULT_THEME: ColorTheme = 'washi';

export function themeOption(id: string): ThemeOption {
  return THEMES.find(t => t.id === id) ?? THEMES[0];
}

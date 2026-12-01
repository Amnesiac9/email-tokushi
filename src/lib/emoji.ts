// Emoji for the editor's picker (data from unicode-emoji-json, loaded the
// first time the picker opens) and the emoticons that typing turns into emoji.

import { PREF_RECENT_EMOJI, readPref, writePref } from '$lib/stores/persist';

export interface Emoji {
  char: string;
  name: string;
}

export interface EmojiGroup {
  id:     string;
  name:   string;
  /** Shown on the group's tab. */
  icon:   string;
  emojis: Emoji[];
}

/** Newest emoji version offered: newer ones may be missing from the system's emoji font. */
const MAX_VERSION = 15.0;

const GROUPS: Record<string, { name: string; icon: string }> = {
  smileys_emotion: { name: 'Smileys and emotion', icon: '😀' },
  people_body:     { name: 'People',              icon: '👋' },
  animals_nature:  { name: 'Animals and nature',  icon: '🐻' },
  food_drink:      { name: 'Food and drink',      icon: '🍔' },
  travel_places:   { name: 'Travel and places',   icon: '🚗' },
  activities:      { name: 'Activities',          icon: '⚽' },
  objects:         { name: 'Objects',             icon: '💡' },
  symbols:         { name: 'Symbols',             icon: '❤️' },
  flags:           { name: 'Flags',               icon: '🏳️' },
};

interface RawGroup {
  name:   string;
  slug:   string;
  emojis: { emoji: string; name: string; emoji_version: string }[];
}

let loading: Promise<EmojiGroup[]> | null = null;

/** Every emoji, by group (loaded once). */
export function loadEmoji(): Promise<EmojiGroup[]> {
  loading ??= import('unicode-emoji-json/data-by-group.json').then(module =>
    (module.default as RawGroup[]).map(g => ({
      id:     g.slug,
      name:   GROUPS[g.slug]?.name ?? g.name,
      icon:   GROUPS[g.slug]?.icon ?? g.emojis[0]?.emoji ?? '',
      emojis: g.emojis
        .filter(e => parseFloat(e.emoji_version) <= MAX_VERSION)
        .map(e => ({ char: e.emoji, name: e.name })),
    })));
  return loading;
}

/** Emoji whose name has every word of `query` (as word starts), best first. */
export function searchEmoji(groups: EmojiGroup[], query: string): Emoji[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  const first: Emoji[] = [];
  const rest: Emoji[] = [];
  for (const g of groups) {
    for (const e of g.emojis) {
      const parts = e.name.toLowerCase().split(/[\s:,-]+/);
      if (!words.every(w => parts.some(p => p.startsWith(w)))) continue;
      (parts[0].startsWith(words[0]) ? first : rest).push(e);
    }
  }
  return [...first, ...rest];
}

// ── Recently used ────────────────────────────────────────────────────────────

const RECENT_MAX = 27;

export function recentEmoji(): string[] {
  const saved = readPref<string[]>(PREF_RECENT_EMOJI);
  return Array.isArray(saved) ? saved : [];
}

export function rememberEmoji(char: string) {
  writePref(PREF_RECENT_EMOJI, [char, ...recentEmoji().filter(c => c !== char)].slice(0, RECENT_MAX));
}

// ── Emoticons ────────────────────────────────────────────────────────────────

/**
 * What typing turns into emoji (when Settings → Composing → Emoji is on),
 * after a space or at the start of a line, as Outlook does.
 */
export const EMOTICONS: [string, string][] = [
  [':)', '🙂'], [':-)', '🙂'],
  [':(', '🙁'], [':-(', '🙁'],
  [';)', '😉'], [';-)', '😉'],
  [':D', '😀'], [':-D', '😀'],
  [':P', '😛'], [':-P', '😛'], [':p', '😛'], [':-p', '😛'],
  [':O', '😮'], [':-O', '😮'], [':o', '😮'], [':-o', '😮'],
  [':|', '😐'], [':-|', '😐'],
  [':/', '😕'], [':-/', '😕'],
  [":'(", '😢'],
  [':*', '😘'], [':-*', '😘'],
  ['>:(', '😠'],
  ['O:)', '😇'],
  ['B-)', '😎'],
  ['<3', '❤️'],
  ['</3', '💔'],
];

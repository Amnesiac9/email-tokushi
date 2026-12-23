// The word a right-click in the editor is on, and its corrections from the
// system's spell checker (src-tauri/src/spelling.rs).

import type { EditorView } from '@tiptap/pm/view';
import { api } from '$lib/api';

export interface Word {
  text: string;
  from: number;
  to:   number;
}

export interface Misspelling extends Word {
  /** Best first; may be empty. */
  suggestions: string[];
}

const WORDS = /[\p{L}\p{M}]+(?:['’][\p{L}\p{M}]+)*/gu;
/** Written without spaces between words: not for a word list. */
const UNSPACED = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Thai}\p{Script=Lao}\p{Script=Khmer}\p{Script=Myanmar}]/u;
/** Beside these it's part of an address, a file name, a code. */
const JOINED = /[\d@#/\\_]/;
/** The menu doesn't wait longer than this for corrections. */
const WAIT_MS = 600;

/** The word at `pos`, when the click `e` is on it (not past the end of its line). */
export function wordAt(view: EditorView, pos: number, e: MouseEvent): Word | null {
  const $pos = view.state.doc.resolve(pos);
  if (!$pos.parent.isTextblock) return null;
  const start = $pos.start();
  const text = $pos.parent.textBetween(0, $pos.parent.content.size, undefined, '\ufffc');
  const offset = pos - start;
  for (const m of text.matchAll(WORDS)) {
    const end = m.index + m[0].length;
    if (offset < m.index || offset > end) continue;
    if (UNSPACED.test(m[0]) || JOINED.test(text[m.index - 1] ?? '') || JOINED.test(text[end] ?? '')) return null;
    const word = { text: m[0], from: start + m.index, to: start + end };
    // A selection of more than the word is what the menu is for.
    const { from, to, empty } = view.state.selection;
    if (!empty && (from < word.from || to > word.to)) return null;
    const a = view.coordsAtPos(word.from, 1);
    const b = view.coordsAtPos(word.to, -1);
    const oneLine = Math.abs(a.top - b.top) < 2;
    if (oneLine && (e.clientX < a.left - 3 || e.clientX > b.right + 3 || e.clientY < a.top - 3 || e.clientY > b.bottom + 3)) return null;
    return word;
  }
  return null;
}

/** The word with its corrections, or `null` when it's spelled right (or can't be checked). */
export async function misspelled(word: Word): Promise<Misspelling | null> {
  const late = new Promise<null>(resolve => setTimeout(() => resolve(null), WAIT_MS));
  // Dictionaries have the plain apostrophe.
  const curly = word.text.includes('’');
  const found = await Promise.race([api.checkSpelling(word.text.replaceAll('’', "'")).catch(() => null), late]);
  return found && { ...word, suggestions: curly ? found.map(s => s.replaceAll("'", '’')) : found };
}

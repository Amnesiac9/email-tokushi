// The compose editor's TipTap extensions, shared so HTML can be put in the
// editor's own form outside an editor (to recognise a signature in a draft).

import { Extension, generateHTML, generateJSON, textInputRule, type Extensions } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { TextStyle } from '@tiptap/extension-text-style';
import Color from '@tiptap/extension-color';
import FontFamily from '@tiptap/extension-font-family';
import Image from '@tiptap/extension-image';
import Link from '@tiptap/extension-link';
import Underline from '@tiptap/extension-underline';
import { EMOTICONS } from '$lib/emoji';

/** Extensions that define the document (no editor-only UI like placeholders). */
export function documentExtensions(): Extensions {
  return [
    StarterKit,
    Underline,
    TextStyle,
    Color,
    FontFamily,
    Image.configure({ inline: true, allowBase64: true }),
    Link.configure({ openOnClick: false, HTMLAttributes: { rel: 'noopener noreferrer' } }),
  ];
}

let shared: Extensions | null = null;

/** `html` as the editor would write it (empty for empty input). */
export function asEditorHtml(html: string): string {
  if (!html.trim()) return '';
  shared ??= documentExtensions();
  return generateHTML(generateJSON(html, shared), shared);
}

const escapeRegExp = (s: string) => s.replace(/[.*+?^${}()|[\]\\/]/g, '\\$&');

/**
 * Typed emoticons become emoji (":)" → 🙂), after a space or at the start
 * of a line; Backspace right after puts the text back (TipTap's undoable
 * input rules).
 */
export const Emoticons = Extension.create({
  name: 'emoticons',
  addInputRules() {
    return EMOTICONS.map(([text, emoji]) =>
      textInputRule({ find: new RegExp(`(?:^|\\s)(${escapeRegExp(text)})$`), replace: emoji }));
  },
});

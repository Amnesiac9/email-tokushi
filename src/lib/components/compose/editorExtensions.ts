// The compose editor's TipTap extensions, shared so HTML can be put in the
// editor's own form outside an editor (to recognise a signature in a draft).

import { Extension, generateHTML, generateJSON, textInputRule, type Extensions } from '@tiptap/core';
import { Plugin, TextSelection } from '@tiptap/pm/state';
import type { Node as PMNode } from '@tiptap/pm/model';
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

/**
 * Up / Down that always reach the next line.  WebKitGTK's caret gets stuck
 * on line breaks at the end of a paragraph and on empty paragraphs (e.g.
 * the blank lines above a signature), so when an arrow press didn't move
 * the caret, it moves a line here: past the next line break, or into the
 * next paragraph (Up: the same, backwards).
 */
export const LineArrows = Extension.create({
  name: 'lineArrows',
  addProseMirrorPlugins() {
    return [
      new Plugin({
        props: {
          handleKeyDown(view, event) {
            if ((event.key !== 'ArrowDown' && event.key !== 'ArrowUp')
              || event.shiftKey || event.altKey || event.ctrlKey || event.metaKey || !view.state.selection.empty) {
              return false;
            }
            const down = event.key === 'ArrowDown';
            const before = view.state.selection.head;
            // After the browser's own move (its default action, which updates
            // the DOM selection before any timer runs).
            setTimeout(() => {
              if (view.isDestroyed || view.state.selection.head !== before) return;
              const dom = view.dom.ownerDocument.getSelection();
              if (dom?.focusNode && view.dom.contains(dom.focusNode)
                && view.posAtDOM(dom.focusNode, dom.focusOffset) !== before) return;
              const target = lineStep(view.state.doc, before, down);
              if (target === null) return;
              view.dispatch(view.state.tr.setSelection(TextSelection.near(view.state.doc.resolve(target), down ? 1 : -1)).scrollIntoView());
            }, 0);
            return false;
          },
        },
      }),
    ];
  },
});

/** Where a line down (or up) from `pos` starts: past a line break, or in the next textblock. */
function lineStep(doc: PMNode, pos: number, down: boolean): number | null {
  const $pos = doc.resolve(pos);
  const parent = $pos.parent;
  if (!parent.isTextblock) return null;
  if (down) {
    for (let i = $pos.index(); i < parent.childCount; i++) {
      const child = parent.child(i);
      if (child.type.name === 'hardBreak') return $pos.start() + offsetOf(parent, i) + child.nodeSize;
    }
    const after = $pos.after();
    return after < doc.content.size ? after + 1 : null;
  }
  for (let i = $pos.index() - 1; i >= 0; i--) {
    const child = parent.child(i);
    if (child.type.name === 'hardBreak') return $pos.start() + offsetOf(parent, i);
  }
  const start = $pos.before();
  return start > 0 ? start - 1 : null;
}

function offsetOf(parent: PMNode, index: number): number {
  let offset = 0;
  for (let i = 0; i < index; i++) offset += parent.child(i).nodeSize;
  return offset;
}

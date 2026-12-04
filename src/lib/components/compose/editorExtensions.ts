// The compose editor's TipTap extensions, shared so HTML can be put in the
// editor's own form outside an editor (to recognise a signature in a draft).

import { Extension, generateHTML, generateJSON, InputRule, textInputRule, wrappingInputRule, type Extensions } from '@tiptap/core';
import { Plugin, TextSelection } from '@tiptap/pm/state';
import { findWrapping } from '@tiptap/pm/transform';
import type { Node as PMNode, NodeType } from '@tiptap/pm/model';
import StarterKit from '@tiptap/starter-kit';
import { TextStyle } from '@tiptap/extension-text-style';
import Color from '@tiptap/extension-color';
import FontFamily from '@tiptap/extension-font-family';
import Image from '@tiptap/extension-image';
import Link from '@tiptap/extension-link';
import Underline from '@tiptap/extension-underline';
import { EMOTICONS } from '$lib/emoji';

/**
 * Extensions that define the document (no editor-only UI like placeholders).
 * `resizableImages`: images get corner handles to drag to a size (kept in
 * their `width` / `height`, which mail clients honour).
 */
export function documentExtensions({ resizableImages = false } = {}): Extensions {
  return [
    // StarterKit 3 brings its own Link and Underline; ours (configured) replace them.
    StarterKit.configure({ link: false, underline: false }),
    Underline,
    TextStyle,
    Color,
    FontFamily,
    Image.configure({
      inline: true,
      allowBase64: true,
      resize: resizableImages && {
        enabled: true,
        directions: ['top-left', 'top-right', 'bottom-left', 'bottom-right'],
        minWidth: 16,
        minHeight: 16,
        alwaysPreserveAspectRatio: true,
      },
    }),
    Link.configure({ openOnClick: false, HTMLAttributes: { rel: 'noopener noreferrer' } }),
    ListStyles,
  ];
}

/** `<ol type>` → its CSS (attribute selectors can't tell `a` from `A`). */
const LIST_STYLE: Record<string, string> = { a: 'lower-alpha', A: 'upper-alpha', i: 'lower-roman', I: 'upper-roman' };

/**
 * Lettered and roman lists carry their style inline as well as in `type`,
 * so they show that way here (the app's CSS resets lists) and in mail
 * clients that ignore `type`.
 */
const ListStyles = Extension.create({
  name: 'listStyles',
  addGlobalAttributes() {
    return [{
      types: ['orderedList'],
      attributes: {
        listStyle: {
          default: null,
          parseHTML: () => null,
          renderHTML: attrs => {
            const style = LIST_STYLE[attrs.type as string];
            return style ? { style: `list-style-type: ${style}` } : {};
          },
        },
      },
    }];
  },
});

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
 * Lists as Outlook makes them while you type: "- ", "* " or "• " starts a
 * bulleted list; "1. " or "1) " (any number up to 999) a numbered one
 * starting there; "a. ", "A) ", "i. ", "I) " a lettered or roman one.  Only
 * at the start of a line (a new paragraph, or after Shift+Enter), never in
 * the middle of a sentence.  Backspace right after puts the typed text back
 * (TipTap's undoable input rules).  Runs before StarterKit's own rules.
 */
export const AutoLists = Extension.create({
  name: 'autoLists',
  priority: 1000,
  addInputRules() {
    const { bulletList, orderedList } = this.editor.schema.nodes;
    if (!bulletList || !orderedList) return [];
    const BULLET = /^\s*([-*•])\s$/;
    const NUMBER = /^(\d{1,3}|[aAiI])[.)]\s$/;
    return [
      wrappingInputRule({ find: BULLET, type: bulletList }),
      wrappingInputRule({
        find: NUMBER,
        type: orderedList,
        getAttributes: m => orderedAttrs(m[1]),
        // "3. " right under a list that ends at 2 carries it on.
        joinPredicate: (m, node) => /^\d+$/.test(m[1]) && !node.attrs.type
          && node.childCount + node.attrs.start === Number(m[1]),
      }),
      afterLineBreak(/(?<=\n)[ \t]*([-*•])\s$/, bulletList, () => ({})),
      afterLineBreak(/(?<=\n)(\d{1,3}|[aAiI])[.)]\s$/, orderedList, m => orderedAttrs(m[1])),
    ];
  },
});

/** `<ol>` attributes for a typed marker: a number to start at, or a letter style. */
function orderedAttrs(marker: string): Record<string, unknown> {
  return /^\d+$/.test(marker) ? { start: Number(marker), type: null } : { start: 1, type: marker };
}

/**
 * A list started on a line after Shift+Enter: the line break goes, the rest
 * of the paragraph becomes its own paragraph, and that's wrapped in the list.
 * In input rules' text a line break reads as "\n"; `find` only looks behind
 * for it, as a match must be the paragraph's own text.
 */
function afterLineBreak(find: RegExp, type: NodeType, attrs: (m: RegExpMatchArray) => Record<string, unknown>) {
  return new InputRule({
    find,
    handler: ({ state, range, match }) => {
      const tr = state.tr;
      const at = range.from - 1;
      if (tr.doc.nodeAt(at)?.type.name !== 'hardBreak') return null;
      tr.delete(at, range.to).split(at);
      const block = tr.doc.resolve(at + 2).blockRange();
      const wrapping = block && findWrapping(block, type, attrs(match));
      if (!block || !wrapping) return null;
      tr.wrap(block, wrapping);
    },
  });
}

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

/** Widest an inserted image starts (it can be dragged larger). */
const IMAGE_START_WIDTH = 600;

/**
 * An image's size to insert it at: as it is, or narrowed to fit `room`
 * (and at most IMAGE_START_WIDTH), keeping its shape.  Null if it can't be read.
 */
export function imageStartSize(src: string, room: number): Promise<{ width: number; height: number } | null> {
  return new Promise(resolve => {
    const img = new window.Image();
    img.onload = () => {
      const { naturalWidth: w, naturalHeight: h } = img;
      if (!w || !h) return resolve(null);
      const max = Math.max(80, Math.min(IMAGE_START_WIDTH, room));
      resolve(w <= max ? { width: w, height: h } : { width: max, height: Math.round((h * max) / w) });
    };
    img.onerror = () => resolve(null);
    img.src = src;
  });
}

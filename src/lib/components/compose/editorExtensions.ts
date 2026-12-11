// The compose editor's TipTap extensions, shared so HTML can be put in the
// editor's own form outside an editor (to recognise a signature in a draft).

import { Extension, generateHTML, generateJSON, InputRule, textInputRule, wrappingInputRule, type Extensions } from '@tiptap/core';
import { Plugin, PluginKey, Selection, TextSelection } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import { findWrapping } from '@tiptap/pm/transform';
import type { Node as PMNode, NodeType } from '@tiptap/pm/model';
import StarterKit from '@tiptap/starter-kit';
import { BackgroundColor, TextStyle } from '@tiptap/extension-text-style';
import Color from '@tiptap/extension-color';
import FontFamily from '@tiptap/extension-font-family';
import Image from '@tiptap/extension-image';
import Link from '@tiptap/extension-link';
import Underline from '@tiptap/extension-underline';
import { EMOTICONS } from '$lib/emoji';
import { forgetSelection, paintSelection } from '$lib/textSelection';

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
    // Highlight (as Outlook sends it: a span's background colour).
    BackgroundColor,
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
    Indent,
  ];
}

/** Indent steps (Tab / Shift+Tab), as Outlook's: 40px each. */
const INDENT_STEP = 40;
const MAX_INDENT = 8;
const INDENTED = ['paragraph', 'heading'];

/**
 * Paragraph indents: a selection (or the cursor at a line's start) moves
 * right with Tab and back with Shift+Tab, kept as `margin-left` (which
 * mail clients show).  In lists, Tab / Shift+Tab nest and un-nest the
 * items instead (TipTap's list keymap).
 */
export const Indent = Extension.create({
  name: 'indent',
  priority: 1000,
  addGlobalAttributes() {
    return [{
      types: INDENTED,
      attributes: {
        indent: {
          default: 0,
          parseHTML: el => {
            const px = parseFloat((el as HTMLElement).style.marginLeft) || 0;
            return Math.max(0, Math.min(MAX_INDENT, Math.round(px / INDENT_STEP)));
          },
          renderHTML: attrs => (attrs.indent ? { style: `margin-left: ${attrs.indent * INDENT_STEP}px` } : {}),
        },
      },
    }];
  },
  addKeyboardShortcuts() {
    const shift = (by: 1 | -1) => () => {
      const { state, view } = this.editor;
      const { selection } = state;
      // Lists nest instead (handled by the list keymap after this).
      if (this.editor.isActive('listItem')) return false;
      // Tab mid-line with nothing selected isn't an indent.
      if (by > 0 && selection.empty && selection.$from.parentOffset > 0) return false;
      const tr = state.tr;
      state.doc.nodesBetween(selection.from, selection.to, (node, pos) => {
        if (!INDENTED.includes(node.type.name)) return true;
        const indent = Math.max(0, Math.min(MAX_INDENT, (node.attrs.indent ?? 0) + by));
        if (indent !== node.attrs.indent) tr.setNodeMarkup(pos, undefined, { ...node.attrs, indent });
        return false;
      });
      if (!tr.docChanged) return by < 0 ? false : true;
      view.dispatch(tr);
      return true;
    };
    return { Tab: shift(1), 'Shift-Tab': shift(-1) };
  },
});

/**
 * The lines the selection touches (Shift+Enter breaks) become paragraphs of
 * their own, so a list made from them gets an item per line; the lines
 * before and after them in the same paragraph stay as they were.  A line
 * counts when the selection has some of it (or the cursor is in it): not
 * when the selection only starts at its end or ends at its start.
 */
export function splitLinesInSelection(state: import('@tiptap/pm/state').EditorState, tr: import('@tiptap/pm/state').Transaction) {
  const { doc } = state;
  const selection = state.selection;
  let { from, to } = selection;
  if (from < to) {
    // Starting at a line's end, or ending at a line's start, doesn't take that line.
    const $from = doc.resolve(from);
    if ($from.nodeAfter?.type.name === 'hardBreak') from += 1;
    else if ($from.parent.isTextblock && $from.parentOffset === $from.parent.content.size) {
      const next = Selection.findFrom(doc.resolve($from.after()), 1, true);
      if (next && next.from < to) from = next.from;
    }
    const $to = doc.resolve(to);
    if ($to.nodeBefore?.type.name === 'hardBreak' && to - 1 > from) to -= 1;
    else if ($to.parent.isTextblock && $to.parentOffset === 0) {
      const prev = Selection.findFrom(doc.resolve($to.before()), -1, true);
      if (prev && prev.to > from) to = prev.to;
    }
  }

  /** Breaks to turn into paragraph ends (`drop`: a paragraph's last, just deleted). */
  const cuts: { pos: number; drop: boolean }[] = [];
  doc.nodesBetween(from, to, (node, pos) => {
    if (!node.isTextblock) return true;
    const contentStart = pos + 1;
    const contentEnd = contentStart + node.content.size;
    const breaks: number[] = [];
    node.forEach((child, offset) => {
      if (child.type.name === 'hardBreak') breaks.push(contentStart + offset);
    });
    const before = breaks.filter(b => b < from);
    const inside = breaks.filter(b => b >= from && b < to);
    const after = breaks.filter(b => b >= to);
    // The line before the first one touched ends its own paragraph (and keeps
    // a last empty line); the touched lines get one each; so does what follows.
    if (before.length) cuts.push({ pos: before[before.length - 1], drop: false });
    for (const b of inside) cuts.push({ pos: b, drop: b + 1 === contentEnd });
    if (after.length) cuts.push({ pos: after[0], drop: after[0] + 1 === contentEnd });
    return false;
  });
  if (!cuts.length && from === selection.from && to === selection.to) return;
  // From the end, so the positions before stay valid.
  for (const { pos, drop } of cuts.sort((a, b) => b.pos - a.pos)) {
    tr.delete(pos, pos + 1);
    if (!drop) tr.split(pos);
  }
  // The selection, without the edges left out above: the list takes its
  // lines.  A break turned into a paragraph end moves what comes after it
  // one place on (a deleted one, one back); a position just before a break
  // stays on its line, one just after goes to the next.
  const moved = (p: number) => p + cuts.reduce((n, c) => n + (c.pos < p ? (c.drop ? -1 : 1) : 0), 0);
  tr.setSelection(TextSelection.create(tr.doc, moved(from), moved(to)));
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
/**
 * A click on a list's number or bullet (drawn by CSS, so not text to
 * select) puts the cursor at the start of that item, as in Outlook:
 * Backspace then takes the number off, or the list button does.  Browsers
 * differ in where such a click lands; this makes it the same everywhere.
 */
export const ListMarkerClicks = Extension.create({
  name: 'listMarkerClicks',
  addProseMirrorPlugins() {
    return [
      new Plugin({
        props: {
          handleDOMEvents: {
            mousedown(view, event) {
              if (event.button !== 0 || event.shiftKey || event.detail > 1) return false;
              const target = event.target as HTMLElement | null;
              // The marker belongs to its <li>; next to it is the list's own padding.
              let item = target?.closest('li') ?? null;
              if (!item && target && /^(OL|UL)$/.test(target.tagName)) {
                item = [...target.children].find((li): li is HTMLLIElement => {
                  const r = li.getBoundingClientRect();
                  return li.tagName === 'LI' && event.clientY >= r.top && event.clientY < r.bottom;
                }) ?? null;
              }
              const text = item?.firstElementChild;
              if (!item || !text || !view.dom.contains(item)) return false;
              // Only left of the item's text: a click on the text is a normal click.
              if (event.clientX >= text.getBoundingClientRect().left) return false;
              let pos: number;
              try {
                pos = view.posAtDOM(text, 0);
              } catch {
                return false;
              }
              event.preventDefault();
              view.focus();
              view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, pos)));
              return true;
            },
          },
        },
      }),
    ];
  },
});

/**
 * The selection painted on the text only (see textSelection.ts): after each
 * update, so it goes in the same frame as deleted text, and on focus / blur.
 */
export const TextOnlySelection = Extension.create({
  name: 'textOnlySelection',
  addProseMirrorPlugins() {
    return [
      new Plugin({
        view: view => {
          paintSelection(view);
          return { update: paintSelection, destroy: () => forgetSelection(view) };
        },
        props: {
          handleDOMEvents: {
            focus: view => { paintSelection(view); return false; },
            blur: view => { paintSelection(view); return false; },
          },
        },
      }),
    ];
  },
});

/**
 * Pictures inside a text selection get `in-selection` (a tint, where the
 * selection is painted on text only: textSelection.ts).
 */
export const SelectedImages = Extension.create({
  name: 'selectedImages',
  addProseMirrorPlugins() {
    return [
      new Plugin({
        props: {
          decorations(state) {
            const { from, to, empty } = state.selection;
            if (empty || !(state.selection instanceof TextSelection)) return null;
            const marks: Decoration[] = [];
            state.doc.nodesBetween(from, to, (node, pos) => {
              if (node.type.name === 'image') marks.push(Decoration.node(pos, pos + node.nodeSize, { class: 'in-selection' }));
            });
            return marks.length ? DecorationSet.create(state.doc, marks) : null;
          },
        },
      }),
    ];
  },
});

/**
 * A picture pasted in WebKitGTK (the Linux app) arrives as a `blob:` URL,
 * which only this page can read: the paste event doesn't carry the picture
 * as a file, so the engine's own paste puts it in.  Sent like that it's
 * blank everywhere else.  Each one becomes a `data:` URI (sent as an inline
 * part, like an inserted picture), sized to fit the editor as inserted
 * ones are.  One that can't be read (a draft's, from an earlier session)
 * stays as it is.
 */
export const PastedImages = Extension.create({
  name: 'pastedImages',
  addProseMirrorPlugins() {
    return [
      new Plugin({
        view(view) {
          const read = new Map<string, Promise<ReadImage | null>>();
          let destroyed = false;
          const replace = (src: string, image: ReadImage) => {
            if (destroyed) return;
            const { tr } = view.state;
            view.state.doc.descendants((node, pos) => {
              if (node.type.name !== 'image' || node.attrs.src !== src) return;
              const size = node.attrs.width ? {} : image.size ?? {};
              tr.setNodeMarkup(pos, undefined, { ...node.attrs, src: image.src, alt: node.attrs.alt || 'Image', ...size });
            });
            // Part of the paste: undo takes the picture out, not back to `blob:`.
            if (tr.docChanged) view.dispatch(tr.setMeta('addToHistory', false));
          };
          const check = () => {
            const blobs = new Set<string>();
            view.state.doc.descendants(node => {
              const src = node.type.name === 'image' ? String(node.attrs.src ?? '') : '';
              if (src.startsWith('blob:')) blobs.add(src);
            });
            for (const src of blobs) {
              let job = read.get(src);
              if (!job) {
                job = readBlobImage(src, view.dom.clientWidth - 12);
                read.set(src, job);
              }
              job.then(image => image && replace(src, image));
            }
          };
          check();
          return {
            update(v, prev) {
              if (v.state.doc !== prev.doc) check();
            },
            destroy() {
              destroyed = true;
            },
          };
        },
      }),
    ];
  },
});

interface ReadImage {
  src:  string;
  size: { width: number; height: number } | null;
}

/** A `blob:` picture as a `data:` URI and the size to show it at. */
async function readBlobImage(src: string, room: number): Promise<ReadImage | null> {
  try {
    const blob = await (await fetch(src)).blob();
    if (!blob.type.startsWith('image/')) return null;
    const data = await new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result));
      reader.onerror = () => reject(reader.error);
      reader.readAsDataURL(blob);
    });
    return { src: data, size: await imageStartSize(data, room) };
  } catch {
    return null;
  }
}

const linkTargetKey = new PluginKey<DecorationSet>('linkTarget');

/**
 * Keeps the text a link is being made from highlighted while the link
 * popover has the focus (the selection itself doesn't show then).
 * `markLinkTarget(view, range)` sets it; `null` clears it.
 */
export const LinkTarget = Extension.create({
  name: 'linkTarget',
  addProseMirrorPlugins() {
    return [
      new Plugin<DecorationSet>({
        key: linkTargetKey,
        state: {
          init: () => DecorationSet.empty,
          apply(tr, set) {
            const meta = tr.getMeta(linkTargetKey) as { from: number; to: number } | null | undefined;
            if (meta === null) return DecorationSet.empty;
            if (meta) {
              return meta.from < meta.to
                ? DecorationSet.create(tr.doc, [Decoration.inline(meta.from, meta.to, { class: 'link-target' })])
                : DecorationSet.empty;
            }
            return set.map(tr.mapping, tr.doc);
          },
        },
        props: { decorations: state => linkTargetKey.getState(state) },
      }),
    ];
  },
});

export function markLinkTarget(view: import('@tiptap/pm/view').EditorView, range: { from: number; to: number } | null) {
  view.dispatch(view.state.tr.setMeta(linkTargetKey, range).setMeta('addToHistory', false));
}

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

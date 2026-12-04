// The compose editor's selection painted on the text only, as Outlook shows
// it.  WebKit fills the gaps around selected lines (a list's numbers, the
// space after short lines) and CSS can't turn that off apart from the text's
// own highlight; so where the CSS Custom Highlight API is available (WebKitGTK
// 2.52, Chromium), the native selection is made transparent in the editor
// (`.text-selection`, app.css) and the editor's selection is painted as a
// highlight, which only ever covers text.  Pictures in it are marked by
// `SelectedImages`.
//
// Painted from the editor's own selection after each of its updates (the
// `TextOnlySelection` extension), with a Range made for it: the DOM
// selection's live Range moved onto other text when the selected text was
// deleted, and `selectionchange` (which cleared it) only came after a paint.

import type { EditorView } from '@tiptap/pm/view';

const NAME = 'editor-selection';

/** The browser can paint highlights (else the native selection stays). */
export const textOnlySelection =
  typeof CSS !== 'undefined' && 'highlights' in CSS && typeof Highlight === 'function';

/** The editor whose selection is painted (several can be open). */
let owner: EditorView | null = null;

function clear(view: EditorView) {
  if (owner !== view) return;
  CSS.highlights.delete(NAME);
  owner = null;
}

/** Paint `view`'s selection while it has the focus; clear it otherwise. */
export function paintSelection(view: EditorView) {
  if (!textOnlySelection) return;
  const { from, to, empty } = view.state.selection;
  if (empty || !view.hasFocus() || !view.dom.closest('.text-selection')) {
    clear(view);
    return;
  }
  try {
    const start = view.domAtPos(from);
    const end = view.domAtPos(to);
    const range = document.createRange();
    range.setStart(start.node, start.offset);
    range.setEnd(end.node, end.offset);
    CSS.highlights.set(NAME, new Highlight(range));
    owner = view;
  } catch {
    clear(view);
  }
}

/** The editor is going away. */
export function forgetSelection(view: EditorView) {
  clear(view);
}

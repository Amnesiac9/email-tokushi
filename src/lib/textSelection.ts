// The compose editor's selection painted on the text only, as Outlook shows
// it.  WebKit fills the gaps around selected lines (a list's numbers, the
// space after short lines) and CSS can't turn that off apart from the text's
// own highlight; so where the CSS Custom Highlight API is available (WebKitGTK
// 2.52, Chromium), the native selection is made transparent in the editor
// (`.text-selection`, app.css) and the same range is painted as a highlight,
// which only ever covers text.  Pictures in it are marked by `SelectedImages`.

const NAME = 'editor-selection';

/** The browser can paint highlights (else the native selection stays). */
export const textOnlySelection =
  typeof CSS !== 'undefined' && 'highlights' in CSS && typeof Highlight === 'function';

let users = 0;

function update() {
  const selection = document.getSelection();
  const range = selection && selection.rangeCount && !selection.isCollapsed ? selection.getRangeAt(0) : null;
  const node = range?.commonAncestorContainer;
  const el = node instanceof Element ? node : node?.parentElement;
  // The selection's own range: live, so it follows the selection and the text.
  if (range && el?.closest('.text-selection .ProseMirror')) CSS.highlights.set(NAME, new Highlight(range));
  else CSS.highlights.delete(NAME);
}

/** While an editor is open; returns the cleanup. */
export function paintSelectionOnText(): () => void {
  if (!textOnlySelection) return () => {};
  if (users++ === 0) document.addEventListener('selectionchange', update);
  return () => {
    if (--users > 0) return;
    document.removeEventListener('selectionchange', update);
    CSS.highlights.delete(NAME);
  };
}

<script lang="ts" module>
  /** Highlight colours: light ones, so the text on them reads (the editor shows it dark). */
  const HIGHLIGHTS = ['#ffeb3b', '#a5e887', '#7fdbe8', '#9cc8f7', '#d3b4f0', '#f9a8c9', '#ffc078', '#ff8a80', '#b2dfdb', '#fff3b0'];
  /** Text colours in the right-click menu (black, white and greys aren't sent: the reader's own is used). */
  const TEXT_COLORS = ['#c0392b', '#e67e22', '#d4ac0d', '#27ae60', '#2980b9', '#8e44ad', '#e91e63', '#795548'];
  /** What the Highlight button puts on: the last highlight picked (in any editor). */
  let lastHighlight = HIGHLIGHTS[0];
</script>

<script lang="ts">
  import { onMount, onDestroy, type Snippet } from 'svelte';
  import { Editor, Extension, getMarkRange, type ChainedCommands } from '@tiptap/core';
  import type { EditorView } from '@tiptap/pm/view';
  import Placeholder from '@tiptap/extension-placeholder';
  import ColorPicker from './ColorPicker.svelte';
  import EmojiPicker from './EmojiPicker.svelte';
  import LinkPopover from './LinkPopover.svelte';
  import SignatureMenu, { type SignatureOption } from './SignatureMenu.svelte';
  import Icon from '$lib/components/ui/Icon.svelte';
  import { AutoLists, documentExtensions, Emoticons, imageStartSize, LineArrows, LinkTarget, ListMarkerClicks, markLinkTarget, PastedImages, SelectedImages, splitLinesInSelection, TextOnlySelection } from './editorExtensions';
  import { textOnlySelection } from '$lib/textSelection';
  import { misspelled, wordAt, type Misspelling } from '$lib/spelling';
  import { fontChoices } from '$lib/fonts';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { contextMenu, type MenuItem } from '$lib/stores/contextMenu.svelte';
  import { normalizeEmailColors } from '$lib/emailColors';
  import { api, errorMessage } from '$lib/api';

  let {
    onUpdate,
    plaintextMode = false,
    placeholder   = 'Write your reply…',
    disabled      = false,
    initialHtml   = '',
    autofocus     = false,
    signatures,
    otherSignatures = [],
    onSetUpSignature,
    onAttach,
    after,
  }: {
    onUpdate:       (html: string, text: string) => void;
    plaintextMode?: boolean;
    placeholder?:   string;
    disabled?:      boolean;
    initialHtml?:   string;
    /** Put the cursor at the start of the text once the editor is ready. */
    autofocus?:     boolean;
    /**
     * The sending account's signatures, offered by the Insert signature
     * dropdown (no button when this is left out).
     */
    signatures?:    SignatureOption[];
    /** Other accounts' signatures, at the bottom of that dropdown. */
    otherSignatures?: SignatureOption[];
    /** Where signatures are written (the dropdown's last item). */
    onSetUpSignature?: () => void;
    /** Files picked with "Attach file" (no button without it). */
    onAttach?:      (files: File[]) => void;
    /** Shown under the text, scrolling with it (e.g. the quoted original). */
    after?:         Snippet;
  } = $props();

  // ── Rich text (Tiptap) ────────────────────────────────────────────────────────
  let editorEl  = $state<HTMLDivElement | null>(null);
  let editor    = $state<Editor | null>(null);

  // Toolbar active states
  let isBold        = $state(false);
  let isItalic      = $state(false);
  let isUnderline   = $state(false);
  let isBullet      = $state(false);
  let isOrdered     = $state(false);
  let currentColor  = $state<string | null>(null);
  let currentHighlight = $state<string | null>(null);
  let currentFont   = $state('');

  // Emoji panel
  let showEmoji  = $state(false);
  let emojiBtnEl = $state<HTMLButtonElement | null>(null);

  // Color picker popover
  let showColorPicker = $state(false);
  let colorBtnEl      = $state<HTMLButtonElement | null>(null);
  let savedSelection  = $state<{ from: number; to: number } | null>(null);

  // Highlight: the button's colour, and its picker
  let highlight           = $state(lastHighlight);
  let showHighlightPicker = $state(false);
  let highlightBtnEl      = $state<HTMLButtonElement | null>(null);

  // Signature dropdown, link popover, and the bar under a link at the cursor
  let showSignatures = $state(false);
  let signatureBtnEl = $state<HTMLButtonElement | null>(null);
  let linkDialog     = $state<{ text: string; href: string; editing: boolean; from: number; to: number } | null>(null);
  let linkBar        = $state<{ href: string; left: number; top: number } | null>(null);

  const fonts = $derived(fontChoices(currentFont));

  function refreshActiveStates() {
    if (!editor) return;
    isBold       = editor.isActive('bold');
    isItalic     = editor.isActive('italic');
    isUnderline  = editor.isActive('underline');
    isBullet     = editor.isActive('bulletList');
    isOrdered    = editor.isActive('orderedList');
    currentColor = editor.getAttributes('textStyle').color ?? null;
    currentHighlight = editor.getAttributes('textStyle').backgroundColor ?? null;
    currentFont  = editor.getAttributes('textStyle').fontFamily ?? '';
    placeLinkBar();
  }

  /** The link bar shows under a link the cursor is in, while the editor has focus. */
  function placeLinkBar() {
    if (!editor || editor.isDestroyed || !editor.isFocused || !editor.isActive('link') || linkDialog) {
      linkBar = null;
      return;
    }
    const href = (editor.getAttributes('link').href as string | undefined) ?? '';
    const range = getMarkRange(editor.state.selection.$from, editor.schema.marks.link);
    const at = editor.view.coordsAtPos(range?.from ?? editor.state.selection.from);
    const end = editor.view.coordsAtPos(range?.to ?? editor.state.selection.from);
    linkBar = {
      href,
      left: Math.max(8, Math.min(at.left, window.innerWidth - 360)),
      top: Math.max(at.bottom, end.bottom) + 4,
    };
  }

  /** Ctrl+K in the text opens the link dialog. */
  const LinkShortcut = Extension.create({
    name: 'linkShortcut',
    addKeyboardShortcuts: () => ({
      'Mod-k': () => {
        openLinkDialog();
        return true;
      },
    }),
  });

  /** Ctrl+Shift+H highlights (or un-highlights) as the Highlight button does. */
  const HighlightShortcut = Extension.create({
    name: 'highlightShortcut',
    addKeyboardShortcuts: () => ({
      'Mod-Shift-h': () => {
        toggleHighlight();
        return true;
      },
    }),
  });

  onMount(() => {
    if (plaintextMode || !editorEl) return;

    editor = new Editor({
      element: editorEl,
      extensions: [
        ...documentExtensions({ resizableImages: true }),
        Placeholder.configure({ placeholder }),
        LineArrows,
        AutoLists,
        LinkShortcut,
        HighlightShortcut,
        LinkTarget,
        ListMarkerClicks,
        PastedImages,
        SelectedImages,
        TextOnlySelection,
        ...(settingsStore.general.autoEmoji ? [Emoticons] : []),
      ],
      content: initialHtml || '',
      editable: !disabled,
      editorProps: {
        handleDOMEvents: { contextmenu: openEditorMenu },
        // Pasted colours as they'd be sent: no black, white or grey text or
        // backgrounds (copied web pages carry them, and they'd show here as
        // unreadable text or highlights), pale tints darkened.
        transformPastedHTML: html => normalizeEmailColors(html),
        // Files dropped on the text are attached (by the compose pane), not
        // put in the text: insert pictures with Paste or Insert image.
        handleDrop(_view, event) {
          return [...(event.dataTransfer?.types ?? [])].includes('Files');
        },
        // A pasted picture (a screenshot, a copied image) goes in where the
        // cursor is.  Copied HTML (with or without pictures) pastes as usual.
        // WebKitGTK doesn't hand the picture over here; it pastes it itself
        // as a `blob:` image, which PastedImages turns into data.
        handlePaste(_view, event) {
          const data = event.clipboardData;
          if (!data || data.types.includes('text/html')) return false;
          const files = data.files.length
            ? [...data.files]
            : [...data.items].filter(i => i.kind === 'file').map(i => i.getAsFile()).filter((f): f is File => !!f);
          const images = files.filter(f => f.type.startsWith('image/'));
          if (!images.length) return false;
          insertImageFiles(images);
          return true;
        },
      },
      onUpdate({ editor: e }) {
        onUpdate(e.getHTML(), e.getText());
      },
      onSelectionUpdate() { refreshActiveStates(); },
      // After the focus change settles (not inside Svelte's update; see below).
      onFocus() { setTimeout(placeLinkBar, 0); },
      onBlur() { setTimeout(placeLinkBar, 0); },
      // Focus changes don't change the toolbar, and the blur when the pane
      // closes comes in the middle of Svelte's update, where state can't change.
      onTransaction({ transaction }) {
        if (!transaction.getMeta('blur') && !transaction.getMeta('focus')) refreshActiveStates();
      },
    });
    if (autofocus) editor.commands.focus('start');
  });

  // ── Insert signature / image, attach files ─────────────────────────────────
  let imageInput  = $state<HTMLInputElement | null>(null);
  let attachInput = $state<HTMLInputElement | null>(null);

  function insertEmoji(char: string) {
    editor?.chain().focus().insertContent(char).run();
  }

  function insertSignature(html: string) {
    if (!editor) return;
    // After text: a blank line first, as new emails start.
    const after = editor.state.selection.$from.parent.textContent.length > 0;
    editor.chain().focus().insertContent(after ? `<p></p>${html}` : html).run();
  }

  /**
   * Inline images go in as data (they're sent as proper inline parts), at
   * most as wide as the editor to start with; drag a corner to resize.
   */
  async function insertImageFiles(files: File[]) {
    for (const file of files) {
      const src = await new Promise<string>((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result));
        reader.onerror = () => reject(reader.error);
        reader.readAsDataURL(file);
      }).catch(() => null);
      if (!src || !editor) continue;
      const room = (editor.view.dom.clientWidth || 640) - 12;
      const size = await imageStartSize(src, room);
      const alt = file.name && file.name !== 'image.png' ? file.name : 'Image';
      editor.chain().focus().setImage({ src, alt, ...(size ?? {}) }).run();
    }
  }

  function onImagesPicked(e: Event) {
    const input = e.target as HTMLInputElement;
    insertImageFiles([...(input.files ?? [])]);
    input.value = '';
  }

  function onFilesPicked(e: Event) {
    const input = e.target as HTMLInputElement;
    const files = [...(input.files ?? [])];
    if (files.length) onAttach?.(files);
    input.value = '';
  }

  onDestroy(() => {
    if (menuShown && contextMenu.menu === menuShown) contextMenu.close();
    clearTimeout(noteTimer);
    editor?.destroy();
    editor = null;
  });

  // ── Plain text fallback ───────────────────────────────────────────────────────
  let plainText = $state('');

  onMount(() => {
    if (plaintextMode && initialHtml) {
      plainText = initialHtml.replace(/<[^>]*>/g, '');
    }
  });

  function handlePlainInput(e: Event) {
    plainText = (e.target as HTMLTextAreaElement).value;
    onUpdate('', plainText);
  }

  // ── Toolbar helpers ───────────────────────────────────────────────────────────
  function cmd(action: () => void) {
    return (e: MouseEvent) => {
      e.preventDefault();
      action();
    };
  }

  /**
   * The list buttons: each line of the selected paragraphs (Shift+Enter
   * breaks included) becomes an item.  In that list already, it goes.
   */
  function toggleList(type: 'bulletList' | 'orderedList') {
    if (!editor) return;
    const chain = editor.chain().focus();
    // Only the lines the selection touches (or the cursor's) become items.
    if (!editor.isActive(type)) chain.command(({ state, tr }) => { splitLinesInSelection(state, tr); return true; });
    (type === 'bulletList' ? chain.toggleBulletList() : chain.toggleOrderedList());
    chain.run();
  }

  // ── Links ─────────────────────────────────────────────────────────────────
  /**
   * Insert link: the popover starts with the selected text as the display
   * text; in a link, it edits that whole link. The text stays highlighted
   * while the popover has the focus.
   */
  function openLinkDialog() {
    if (!editor) return;
    const { state } = editor;
    let { from, to } = state.selection;
    let href = '';
    const editing = editor.isActive('link');
    if (editing) {
      const range = getMarkRange(state.selection.$from, state.schema.marks.link);
      if (range) ({ from, to } = range);
      href = (editor.getAttributes('link').href as string | undefined) ?? '';
    }
    linkDialog = { text: state.doc.textBetween(from, to, ' '), href, editing, from, to };
    linkBar = null;
    markLinkTarget(editor.view, { from, to });
  }

  /** Where the link's text is on screen, for the popover. */
  function linkAnchor() {
    const d = linkDialog;
    if (!editor || editor.isDestroyed || !d) return { top: 0, bottom: 0, left: 0 };
    const start = editor.view.coordsAtPos(d.from);
    const end = editor.view.coordsAtPos(d.to);
    return { top: start.top, bottom: Math.max(start.bottom, end.bottom), left: start.left };
  }

  /** The popover closes: the highlight goes; `refocus` puts the cursor back. */
  function closeLinkDialog(refocus = false) {
    linkDialog = null;
    if (!editor || editor.isDestroyed) return;
    markLinkTarget(editor.view, null);
    if (refocus) editor.commands.focus();
  }

  function saveLink(text: string, href: string) {
    const d = linkDialog;
    closeLinkDialog();
    if (!editor || !d) return;
    const same = d.from !== d.to && text === editor.state.doc.textBetween(d.from, d.to, ' ');
    const chain = editor.chain().focus();
    if (same) {
      // The text stays (and keeps its formatting): link it, or change the address.
      chain.setTextSelection({ from: d.from, to: d.to }).setLink({ href }).setTextSelection(d.to);
    } else {
      // New text, or nothing was selected: the display text goes in, linked.
      chain
        .insertContentAt({ from: d.from, to: d.to }, { type: 'text', text, marks: [{ type: 'link', attrs: { href } }] })
        .unsetMark('link');
    }
    chain.run();
  }

  function removeLink(range?: { from: number; to: number }) {
    closeLinkDialog();
    if (!editor) return;
    const chain = editor.chain().focus();
    if (range) chain.setTextSelection(range);
    chain.extendMarkRange('link').unsetLink().run();
  }

  function openLinkTarget(href: string) {
    if (/^https?:\/\//i.test(href)) api.openLink(href).catch(e => console.error('Could not open link:', e));
  }

  function applyColor(color: string | null) {
    if (!editor) return;
    const sel = savedSelection;
    savedSelection = null;
    const chain = editor.chain().focus();
    if (sel) chain.setTextSelection(sel);
    if (color) chain.setColor(color).run();
    else       chain.unsetColor().run();
  }

  /** Highlight from the picker (`null`: none), on the text selected when it opened. */
  function applyHighlight(color: string | null) {
    if (!editor) return;
    const sel = savedSelection;
    savedSelection = null;
    const chain = editor.chain().focus();
    if (sel) chain.setTextSelection(sel);
    if (color) {
      lastHighlight = highlight = color;
      chain.setBackgroundColor(color).run();
    } else {
      chain.unsetBackgroundColor().run();
    }
  }

  /** The Highlight button: highlighted text loses it, other text gets the last colour. */
  function toggleHighlight() {
    if (!editor) return;
    const chain = editor.chain().focus();
    if (editor.getAttributes('textStyle').backgroundColor) chain.unsetBackgroundColor().run();
    else chain.setBackgroundColor(highlight).run();
  }

  // ── Right-click menu ──────────────────────────────────────────────────────
  /** The menu open on the text: its selection stays marked while it's open. */
  let menuShown: unknown = null;

  /**
   * Right-click on the text: formatting and the clipboard for the
   * selection, or for where the cursor goes (a click outside the selection
   * moves it there, as it does natively), and corrections for a misspelled
   * word there.  Shift+right-click keeps the system's menu.
   */
  function openEditorMenu(view: EditorView, e: MouseEvent): boolean {
    if (e.shiftKey || !editor || disabled) return false;
    const { from, to } = view.state.selection;
    const at = view.posAtCoords({ left: e.clientX, top: e.clientY });
    if (at && (from === to || at.pos < from || at.pos > to)) editor.commands.setTextSelection(at.pos);
    savedSelection = null;
    const mine = ++menuTicket;
    const word = at ? wordAt(view, at.pos, e) : null;
    if (word) {
      // The menu opens once the word is looked up (a moment).
      e.preventDefault();
      e.stopPropagation();
      misspelled(word).then(found => {
        if (mine === menuTicket && editor && !editor.isDestroyed) showEditorMenu(view, e, found);
      });
    } else {
      showEditorMenu(view, e, null);
    }
    return true;
  }

  /** The last right-click: an earlier one's word may still be looked up. */
  let menuTicket = 0;

  function showEditorMenu(view: EditorView, e: MouseEvent, spelling: Misspelling | null) {
    contextMenu.open(e, [...spellingMenu(spelling), ...editorMenu()]);
    menuShown = contextMenu.menu;
    const { from, to, empty } = view.state.selection;
    if (!empty) markLinkTarget(view, { from, to });
    else if (spelling) markLinkTarget(view, { from: spelling.from, to: spelling.to });
  }

  /** Corrections for the word clicked, at the top of the menu. */
  function spellingMenu(m: Misspelling | null): MenuItem[] {
    if (!m) return [];
    return [
      ...m.suggestions.map((s): MenuItem => ({ label: s, strong: true, action: () => { releaseMenu(); correct(m, s); } })),
      ...(m.suggestions.length ? [] : [{ kind: 'header', label: 'No spelling suggestions' } as const]),
      {
        label: 'Add to dictionary',
        action: () => {
          releaseMenu();
          api.addToDictionary(m.text).catch(err => showNote(errorMessage(err)));
        },
      },
      { kind: 'separator' },
    ];
  }

  /** Put a correction in, with the word's formatting (unless the text has changed since). */
  function correct(m: Misspelling, text: string) {
    if (!editor || editor.isDestroyed) return;
    const { doc } = editor.state;
    if (m.to > doc.content.size || doc.textBetween(m.from, m.to) !== m.text) return;
    editor.chain().focus().command(({ tr }) => { tr.insertText(text, m.from, m.to); return true; }).setTextSelection(m.from + text.length).run();
  }

  /** The menu closed (an item, Escape, a click elsewhere): the mark goes. */
  function releaseMenu() {
    if (!menuShown) return;
    menuShown = null;
    if (editor && !editor.isDestroyed && !linkDialog) markLinkTarget(editor.view, null);
  }

  $effect(() => {
    const open = contextMenu.menu;
    if (menuShown && open !== menuShown) releaseMenu();
  });

  function editorMenu(): MenuItem[] {
    const ed = editor!;
    const empty = ed.state.selection.empty;
    const style = ed.getAttributes('textStyle');
    const inLink = ed.isActive('link');
    const act = (fn: () => void) => () => {
      releaseMenu();
      if (editor && !editor.isDestroyed) fn();
    };
    const run = (fn: (chain: ChainedCommands) => ChainedCommands) => act(() => fn(ed.chain().focus()).run());
    return [
      { label: 'Cut', icon: 'scissors', hint: 'Ctrl+X', disabled: empty, action: act(() => copySelection(true)) },
      { label: 'Copy', icon: 'copy', hint: 'Ctrl+C', disabled: empty, action: act(() => copySelection(false)) },
      { label: 'Paste', icon: 'clipboard', hint: 'Ctrl+V', action: act(pasteClipboard) },
      { kind: 'separator' },
      { label: 'Bold', icon: 'bold', hint: 'Ctrl+B', checked: ed.isActive('bold'), action: run(c => c.toggleBold()) },
      { label: 'Italic', icon: 'italic', hint: 'Ctrl+I', checked: ed.isActive('italic'), action: run(c => c.toggleItalic()) },
      { label: 'Underline', icon: 'underline', hint: 'Ctrl+U', checked: ed.isActive('underline'), action: run(c => c.toggleUnderline()) },
      { label: 'Strikethrough', icon: 'strikethrough', hint: 'Ctrl+Shift+S', checked: ed.isActive('strike'), action: run(c => c.toggleStrike()) },
      { kind: 'separator' },
      {
        kind: 'colors', label: 'Highlight', value: style.backgroundColor ?? null, colors: HIGHLIGHTS.slice(0, 8),
        pick: color => act(() => applyHighlight(color))(),
      },
      {
        kind: 'colors', label: 'Text color', value: style.color ?? null, colors: TEXT_COLORS,
        pick: color => act(() => applyColor(color))(),
      },
      { kind: 'separator' },
      { label: 'Bulleted list', icon: 'list', checked: ed.isActive('bulletList'), action: act(() => toggleList('bulletList')) },
      { label: 'Numbered list', icon: 'listOrdered', checked: ed.isActive('orderedList'), action: act(() => toggleList('orderedList')) },
      { kind: 'separator' },
      { label: inLink ? 'Edit link…' : 'Insert link…', icon: 'link', hint: 'Ctrl+K', action: act(openLinkDialog) },
      ...(inLink ? [{ label: 'Remove link', icon: 'unlink' as const, action: act(() => removeLink()) }] : []),
      {
        label: 'Clear formatting', icon: 'removeFormatting', disabled: empty,
        action: run(c => c.unsetMark('bold').unsetMark('italic').unsetMark('underline').unsetMark('strike').unsetMark('code').unsetMark('textStyle')),
      },
      { kind: 'separator' },
      { label: 'Select all', hint: 'Ctrl+A', action: run(c => c.selectAll()) },
      { kind: 'header', label: 'Shift+right-click for the system menu' },
    ];
  }

  /** Cut or copy the selection, as Ctrl+X / Ctrl+C do. */
  function copySelection(cut: boolean) {
    if (!editor) return;
    editor.commands.focus();
    if (document.execCommand(cut ? 'cut' : 'copy')) return;
    // Not allowed here: its text, then.
    const { from, to } = editor.state.selection;
    const text = editor.state.doc.textBetween(from, to, '\n');
    navigator.clipboard.writeText(text)
      .then(() => { if (cut) editor?.chain().focus().deleteSelection().run(); })
      .catch(() => showNote(cut ? 'Press Ctrl+X to cut.' : 'Press Ctrl+C to copy.'));
  }

  /** Paste as Ctrl+V does, where the system lets Tokushi read the clipboard. */
  async function pasteClipboard() {
    if (!editor) return;
    editor.commands.focus();
    try {
      for (const item of await navigator.clipboard.read()) {
        if (!editor || editor.isDestroyed) return;
        const image = item.types.find(t => t.startsWith('image/'));
        if (item.types.includes('text/html')) {
          editor.view.pasteHTML(await (await item.getType('text/html')).text());
        } else if (image) {
          insertImageFiles([new File([await item.getType(image)], 'image.png', { type: image })]);
        } else if (item.types.includes('text/plain')) {
          editor.view.pasteText(await (await item.getType('text/plain')).text());
        } else {
          continue;
        }
        return;
      }
    } catch {
      showNote("Tokushi isn't allowed to read the clipboard here: press Ctrl+V to paste.");
    }
  }

  /** A short note where the menu was (the clipboard couldn't be used). */
  let note = $state<{ text: string; x: number; y: number } | null>(null);
  let noteTimer: ReturnType<typeof setTimeout> | undefined;

  function showNote(text: string) {
    note = { text, ...contextMenu.point };
    clearTimeout(noteTimer);
    noteTimer = setTimeout(() => (note = null), 4000);
  }

  function applyFont(e: Event) {
    if (!editor) return;
    const value = (e.target as HTMLSelectElement).value;
    const sel = savedSelection;
    savedSelection = null;
    const chain = editor.chain().focus();
    if (sel) chain.setTextSelection(sel);
    if (value) chain.setFontFamily(value).run();
    else       chain.unsetFontFamily().run();
  }
</script>

<div class="rte-root" class:text-selection={textOnlySelection}>
  {#if !plaintextMode}
    <!-- ── Formatting toolbar ──────────────────────────────────────────────── -->
    <!-- Controls are out of the Tab order so Tab moves subject → body. -->
    <div class="rte-toolbar">
      <button
        tabindex="-1"
        class="toolbar-btn"
        class:active={isBold}
        onmousedown={cmd(() => editor?.chain().focus().toggleBold().run())}
        title="Bold"
      ><strong>B</strong></button>

      <button
        tabindex="-1"
        class="toolbar-btn"
        class:active={isItalic}
        onmousedown={cmd(() => editor?.chain().focus().toggleItalic().run())}
        title="Italic"
      ><em>I</em></button>

      <button
        tabindex="-1"
        class="toolbar-btn"
        class:active={isUnderline}
        onmousedown={cmd(() => editor?.chain().focus().toggleUnderline().run())}
        title="Underline"
      ><span style="text-decoration:underline">U</span></button>

      <div class="rte-toolbar-sep"></div>

      <!-- Text color -->
      <button
        tabindex="-1"
        bind:this={colorBtnEl}
        class="toolbar-btn color-btn"
        class:active={!!currentColor}
        style:--color-bar={currentColor ?? 'var(--text-tertiary)'}
        onmousedown={cmd(() => {
          if (editor && !showColorPicker) savedSelection = { from: editor.state.selection.from, to: editor.state.selection.to };
          showColorPicker = !showColorPicker;
        })}
        title="Text color"
      >
        <span class="color-a">A</span>
      </button>

      <!-- Highlight: the last colour picked; the arrow picks another -->
      <button
        tabindex="-1"
        class="toolbar-btn color-btn highlight-btn"
        class:active={!!currentHighlight}
        style:--color-bar={highlight}
        onmousedown={cmd(toggleHighlight)}
        title="Highlight (Ctrl+Shift+H)"
      >
        <Icon name="highlighter" size={12} />
      </button>
      <button
        tabindex="-1"
        bind:this={highlightBtnEl}
        class="toolbar-btn split-arrow"
        class:active={showHighlightPicker}
        aria-haspopup="dialog"
        aria-expanded={showHighlightPicker}
        onmousedown={cmd(() => {
          if (editor && !showHighlightPicker) savedSelection = { from: editor.state.selection.from, to: editor.state.selection.to };
          showHighlightPicker = !showHighlightPicker;
        })}
        title="Highlight color"
      >
        <Icon name="arrowDown" size={9} strokeWidth={2.5} />
      </button>

      <!-- Font family -->
      <select
        tabindex="-1"
        class="font-select"
        value={fonts.value}
        onmousedown={() => { if (editor) savedSelection = { from: editor.state.selection.from, to: editor.state.selection.to }; }}
        onchange={applyFont}
        title="Font family"
      >
        {#each fonts.options as f}
          <option value={f.value}>{f.label}</option>
        {/each}
      </select>

      <div class="rte-toolbar-sep"></div>

      <button
        tabindex="-1"
        class="toolbar-btn"
        class:active={isBullet}
        onmousedown={cmd(() => toggleList('bulletList'))}
        title="Bullet list"
      >
        <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <line x1="9" y1="6"  x2="20" y2="6"/>
          <line x1="9" y1="12" x2="20" y2="12"/>
          <line x1="9" y1="18" x2="20" y2="18"/>
          <circle cx="4" cy="6"  r="1.5" fill="currentColor" stroke="none"/>
          <circle cx="4" cy="12" r="1.5" fill="currentColor" stroke="none"/>
          <circle cx="4" cy="18" r="1.5" fill="currentColor" stroke="none"/>
        </svg>
      </button>

      <button
        tabindex="-1"
        class="toolbar-btn"
        class:active={isOrdered}
        onmousedown={cmd(() => toggleList('orderedList'))}
        title="Numbered list"
      >
        <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <line x1="10" y1="6"  x2="21" y2="6"/>
          <line x1="10" y1="12" x2="21" y2="12"/>
          <line x1="10" y1="18" x2="21" y2="18"/>
          <path d="M4 6h1v4" stroke-linecap="round" stroke-linejoin="round"/>
          <path d="M4 10h2" stroke-linecap="round"/>
          <path d="M6 18H4c0-1 2-2 2-3s-1-1.5-2-1" stroke-linecap="round" stroke-linejoin="round"/>
        </svg>
      </button>

      <div class="rte-toolbar-sep"></div>

      <button
        tabindex="-1"
        class="toolbar-btn"
        onmousedown={cmd(openLinkDialog)}
        title="Insert link (Ctrl+K)"
      >
        <Icon name="link" size={13} />
      </button>

      <!-- Insert emoji, image, signature; attach files -->
      <button
        tabindex="-1"
        bind:this={emojiBtnEl}
        class="toolbar-btn"
        class:active={showEmoji}
        onmousedown={cmd(() => (showEmoji = !showEmoji))}
        title="Emoji"
      >
        <Icon name="smile" size={13} />
      </button>
      <button tabindex="-1" class="toolbar-btn" onmousedown={cmd(() => imageInput?.click())} title="Insert image">
        <Icon name="image" size={13} />
      </button>
      {#if signatures}
        <button
          tabindex="-1"
          bind:this={signatureBtnEl}
          class="toolbar-btn signature-btn"
          class:active={showSignatures}
          aria-haspopup="menu"
          aria-expanded={showSignatures}
          onmousedown={cmd(() => (showSignatures = !showSignatures))}
          title="Insert signature"
        >
          <Icon name="signature" size={13} />
          <Icon name="arrowDown" size={9} strokeWidth={2.5} />
        </button>
      {/if}
      {#if onAttach}
        <div class="rte-toolbar-sep"></div>
        <button tabindex="-1" class="toolbar-btn" onmousedown={cmd(() => attachInput?.click())} title="Attach files">
          <Icon name="paperclip" size={13} />
          <span>Attach</span>
        </button>
      {/if}
      <input bind:this={imageInput} type="file" accept="image/*" multiple hidden onchange={onImagesPicked} />
      <input bind:this={attachInput} type="file" multiple hidden onchange={onFilesPicked} />
    </div>

    <!-- ── Tiptap editor mount point ──────────────────────────────────────── -->
    <div class="rte-scroll" onscroll={() => linkBar && placeLinkBar()}>
      <div class="rte-editor" class:rte-editor-fill={!after} bind:this={editorEl}></div>
      {@render after?.()}
    </div>
  {:else}
    <textarea
      class="rte-textarea"
      {placeholder}
      {disabled}
      value={plainText}
      oninput={handlePlainInput}
    ></textarea>
  {/if}
</div>

{#if showSignatures && signatureBtnEl && signatures}
  <SignatureMenu
    anchorEl={signatureBtnEl}
    own={signatures}
    others={otherSignatures}
    onpick={insertSignature}
    onsetup={() => onSetUpSignature?.()}
    onclose={() => (showSignatures = false)}
  />
{/if}

{#if linkDialog}
  {@const d = linkDialog}
  <LinkPopover
    anchor={linkAnchor}
    text={d.text}
    href={d.href}
    editing={d.editing}
    onsave={saveLink}
    onremove={() => removeLink({ from: d.from, to: d.to })}
    onclose={closeLinkDialog}
  />
{/if}

<!-- Under a link at the cursor: where it goes, open, edit, remove. -->
{#if linkBar}
  {@const bar = linkBar}
  <div class="link-bar" style:left="{bar.left}px" style:top="{bar.top}px" role="toolbar" aria-label="Link">
    <Icon name="link" size={12} />
    <span class="link-bar-href" title={bar.href}>{bar.href.replace(/^mailto:/i, '')}</span>
    {#if /^https?:\/\//i.test(bar.href)}
      <button type="button" class="link-bar-btn" title="Open in your browser" onmousedown={cmd(() => openLinkTarget(bar.href))}>
        <Icon name="open" size={12} />
      </button>
    {/if}
    <button type="button" class="link-bar-btn" title="Edit link (Ctrl+K)" onmousedown={cmd(openLinkDialog)}>
      <Icon name="pencil" size={12} />
    </button>
    <button type="button" class="link-bar-btn" title="Remove link" onmousedown={cmd(() => removeLink())}>
      <Icon name="unlink" size={12} />
    </button>
  </div>
{/if}

{#if showEmoji && emojiBtnEl}
  <EmojiPicker
    anchorEl={emojiBtnEl}
    onpick={insertEmoji}
    onclose={() => { showEmoji = false; editor?.commands.focus(); }}
  />
{/if}

{#if showHighlightPicker && highlightBtnEl}
  <ColorPicker
    currentColor={currentHighlight}
    anchorEl={highlightBtnEl}
    palette={HIGHLIGHTS}
    label="Highlight color picker"
    removeLabel="No highlight"
    onSelect={applyHighlight}
    onclose={() => (showHighlightPicker = false)}
  />
{/if}

{#if note}
  <div class="rte-note" role="status" style:left="{note.x}px" style:top="{note.y}px">{note.text}</div>
{/if}

<!-- Color picker popover (outside rte-root so it escapes overflow) -->
{#if showColorPicker && colorBtnEl}
  <ColorPicker
    {currentColor}
    anchorEl={colorBtnEl}
    onSelect={applyColor}
    onclose={() => showColorPicker = false}
  />
{/if}

<style>
  .rte-root {
    display: flex;
    flex-direction: column;
    height: 100%;
    overflow: hidden;
  }

  .rte-toolbar {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 3px 12px;
    border-bottom: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }

  .rte-toolbar-sep {
    width: 1px;
    height: 14px;
    background: var(--border-subtle);
    margin: 0 3px;
    flex-shrink: 0;
  }

  :global(.rte-toolbar .toolbar-btn) {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
    padding: 3px 7px;
    border: 1px solid transparent;
    border-radius: 4px;
    background: transparent;
    color: var(--text-secondary);
    font-size: var(--text-xs);
    cursor: pointer;
    line-height: 1;
    transition: background 0.1s, color 0.1s, border-color 0.1s;
    min-width: 24px;
  }

  :global(.rte-toolbar .toolbar-btn:hover) {
    background: var(--bg-hover, var(--bg-overlay));
    color: var(--text-primary);
    border-color: var(--border-subtle);
  }

  :global(.rte-toolbar .toolbar-btn.active) {
    background: var(--accent-dim);
    color: var(--accent);
    border-color: var(--accent-border);
  }

  /* Color button: letter A with colored underline bar */
  :global(.rte-toolbar .color-btn) {
    padding-bottom: 2px;
    flex-direction: column;
    gap: 1px;
  }

  .color-a {
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    line-height: 1;
  }

  :global(.rte-toolbar .color-btn)::after {
    content: '';
    display: block;
    width: 12px;
    height: 2px;
    background: var(--color-bar, var(--text-tertiary));
    border-radius: 1px;
    transition: background 80ms;
  }

  /* Font select embedded in toolbar */
  .font-select {
    background: transparent;
    border: 1px solid transparent;
    border-radius: 4px;
    color: var(--text-secondary);
    font-size: var(--text-xs);
    font-family: var(--font-sans);
    cursor: pointer;
    padding: 3px 4px;
    max-width: 118px;
    height: 24px;
    transition: border-color 80ms, background 80ms, color 80ms;
    appearance: none;
    -webkit-appearance: none;
    background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='8' height='8' viewBox='0 0 24 24' fill='none' stroke='%235e5a57' stroke-width='2.5'%3E%3Cpath d='M6 9l6 6 6-6'/%3E%3C/svg%3E");
    background-repeat: no-repeat;
    background-position: right 4px center;
    padding-right: 18px;
  }

  .font-select:hover {
    border-color: var(--border-subtle);
    background-color: var(--bg-hover, var(--bg-overlay));
    color: var(--text-primary);
  }

  .font-select:focus {
    outline: none;
    border-color: var(--border-subtle);
  }

  /* Editor area (scrolls together with anything shown after it) */
  .rte-scroll {
    flex: 1;
    display: flex;
    flex-direction: column;
    overflow-y: auto;
    min-height: 0;
  }

  /* 20px in, as the message header and the email above */
  .rte-editor {
    padding: 14px 20px 16px;
    color: var(--text-primary);
    font-size: var(--text-sm);
    line-height: var(--leading-relaxed);
    caret-color: var(--accent);
  }

  .rte-editor-fill { flex: 1; }

  :global(.rte-editor .ProseMirror) {
    outline: none;
    min-height: 80px;
  }

  :global(.rte-editor-fill .ProseMirror) {
    min-height: 100%;
  }

  /* A few lines to write in above whatever follows (the quoted original). */
  .rte-editor:not(.rte-editor-fill) :global(.ProseMirror) {
    min-height: 3.2em;
  }

  :global(.rte-editor .ProseMirror p.is-editor-empty:first-child::before) {
    content: attr(data-placeholder);
    float: left;
    color: var(--text-tertiary);
    pointer-events: none;
    height: 0;
  }

  :global(.rte-editor .ProseMirror a) {
    color: var(--accent);
    text-decoration: underline;
  }

  /* ── Images: drag a corner to resize (handles show on hover / when picked) ── */
  :global(.rte-editor .ProseMirror img) {
    max-width: 100%;
  }

  :global(.rte-editor [data-resize-container]) {
    max-width: 100%;
    vertical-align: bottom;
  }

  :global(.rte-editor [data-resize-wrapper]) {
    max-width: 100%;
    line-height: 0;
  }

  :global(.rte-editor [data-resize-container].ProseMirror-selectednode [data-resize-wrapper]),
  :global(.rte-editor [data-resize-container][data-resize-state='true'] [data-resize-wrapper]) {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  :global(.rte-editor [data-resize-handle]) {
    z-index: 2;
    width: 10px;
    height: 10px;
    margin: -5px;
    border: 1.5px solid var(--bg-elevated);
    border-radius: 2px;
    background: var(--accent);
    opacity: 0;
    transition: opacity 100ms;
  }

  :global(.rte-editor [data-resize-container]:hover [data-resize-handle]),
  :global(.rte-editor [data-resize-container].ProseMirror-selectednode [data-resize-handle]),
  :global(.rte-editor [data-resize-container][data-resize-state='true'] [data-resize-handle]) {
    opacity: 1;
  }

  /* The quoted original below is a frame, and moves up under the pointer as
     an image shrinks: while resizing, the drag (and its release) stays here. */
  .rte-scroll:global(:has([data-resize-state='true']) iframe) {
    pointer-events: none;
  }

  :global(.rte-editor [data-resize-handle='top-left']),
  :global(.rte-editor [data-resize-handle='bottom-right']) { cursor: nwse-resize; }
  :global(.rte-editor [data-resize-handle='top-right']),
  :global(.rte-editor [data-resize-handle='bottom-left']) { cursor: nesw-resize; }

  /* Bullets and numbers (the app's CSS reset takes them off lists). */
  :global(.rte-editor .ProseMirror ul),
  :global(.rte-editor .ProseMirror ol) {
    padding-left: 1.6em;
    margin: 0.2em 0;
  }
  :global(.rte-editor .ProseMirror ul) { list-style: disc; }
  :global(.rte-editor .ProseMirror ul ul) { list-style: circle; }
  :global(.rte-editor .ProseMirror ul ul ul) { list-style: square; }
  :global(.rte-editor .ProseMirror ol) { list-style: decimal; }
  :global(.rte-editor .ProseMirror li > p) { margin: 0; }
  :global(.rte-editor .ProseMirror .link-target) {
    border-radius: 2px;
    background: color-mix(in srgb, var(--accent) 28%, transparent);
  }

  .link-bar {
    position: fixed;
    z-index: 500;
    display: flex;
    align-items: center;
    gap: 4px;
    max-width: 350px;
    padding: 3px 4px 3px 8px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-overlay);
    box-shadow: var(--shadow-md);
    color: var(--text-tertiary);
    font-size: var(--text-xs);
  }

  .link-bar-href {
    min-width: 0;
    margin-right: 2px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--accent);
  }

  .link-bar-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    width: 22px;
    height: 22px;
    padding: 0;
    border: none;
    border-radius: 4px;
    background: none;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .link-bar-btn:hover {
    background: var(--accent-dim);
    color: var(--text-primary);
  }

  :global(.rte-toolbar .signature-btn) { gap: 2px; padding-right: 5px; }

  /* Highlight and its arrow, as one control. */
  :global(.rte-toolbar .highlight-btn) {
    padding-right: 4px;
    border-top-right-radius: 0;
    border-bottom-right-radius: 0;
  }
  :global(.rte-toolbar .split-arrow) {
    align-self: stretch;
    min-width: 0;
    margin-left: -2px;
    padding: 0 3px;
    border-top-left-radius: 0;
    border-bottom-left-radius: 0;
  }

  /* Highlighted text is dark on its (light) highlight in either theme; a
     colour given to the text itself still shows. */
  :global(.rte-editor .ProseMirror span[style*='background-color']) {
    color: #1f1f1f;
  }

  .rte-note {
    position: fixed;
    z-index: 1000;
    max-width: 280px;
    padding: 6px 10px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-overlay);
    box-shadow: var(--shadow-md);
    color: var(--text-secondary);
    font-size: var(--text-xs);
    pointer-events: none;
  }

  .rte-textarea {
    flex: 1;
    resize: none;
    background: transparent;
    border: none;
    outline: none;
    padding: 14px 20px 16px;
    color: var(--text-primary);
    font-size: var(--text-sm);
    font-family: var(--font-sans);
    line-height: var(--leading-relaxed);
    caret-color: var(--accent);
  }

  .rte-textarea::placeholder {
    color: var(--text-tertiary);
  }
</style>

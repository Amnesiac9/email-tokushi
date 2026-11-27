<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { Editor } from '@tiptap/core';
  import StarterKit from '@tiptap/starter-kit';
  import { TextStyle } from '@tiptap/extension-text-style';
  import Color from '@tiptap/extension-color';
  import FontFamily from '@tiptap/extension-font-family';
  import Image from '@tiptap/extension-image';
  import Link from '@tiptap/extension-link';
  import Placeholder from '@tiptap/extension-placeholder';
  import Underline from '@tiptap/extension-underline';
  import ColorPicker from './ColorPicker.svelte';

  let {
    onUpdate,
    plaintextMode = false,
    placeholder   = 'Write your reply…',
    disabled      = false,
    initialHtml   = '',
  }: {
    onUpdate:       (html: string, text: string) => void;
    plaintextMode?: boolean;
    placeholder?:   string;
    disabled?:      boolean;
    initialHtml?:   string;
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
  let currentFont   = $state('');

  // Color picker popover
  let showColorPicker = $state(false);
  let colorBtnEl      = $state<HTMLButtonElement | null>(null);
  let savedSelection  = $state<{ from: number; to: number } | null>(null);

  const FONTS = [
    { value: '',                              label: 'Default'       },
    { value: 'Arial, sans-serif',             label: 'Arial'         },
    { value: 'Georgia, serif',                label: 'Georgia'       },
    { value: "'Courier New', monospace",      label: 'Courier New'   },
    { value: "'Times New Roman', serif",      label: 'Times New Roman' },
    { value: "'Trebuchet MS', sans-serif",    label: 'Trebuchet MS'  },
  ];

  function refreshActiveStates() {
    if (!editor) return;
    isBold       = editor.isActive('bold');
    isItalic     = editor.isActive('italic');
    isUnderline  = editor.isActive('underline');
    isBullet     = editor.isActive('bulletList');
    isOrdered    = editor.isActive('orderedList');
    currentColor = editor.getAttributes('textStyle').color ?? null;
    currentFont  = editor.getAttributes('textStyle').fontFamily ?? '';
  }

  onMount(() => {
    if (plaintextMode || !editorEl) return;

    editor = new Editor({
      element: editorEl,
      extensions: [
        StarterKit,
        Underline,
        TextStyle,
        Color,
        FontFamily,
        Image.configure({ inline: true, allowBase64: true }),
        Link.configure({ openOnClick: false, HTMLAttributes: { rel: 'noopener noreferrer' } }),
        Placeholder.configure({ placeholder }),
      ],
      content: initialHtml || '',
      editable: !disabled,
      onUpdate({ editor: e }) {
        onUpdate(e.getHTML(), e.getText());
      },
      onSelectionUpdate() { refreshActiveStates(); },
      onTransaction()     { refreshActiveStates(); },
    });
  });

  onDestroy(() => {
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

  function addLink() {
    if (!editor) return;
    const prev = editor.getAttributes('link').href as string | undefined;
    const url  = window.prompt('Enter URL', prev ?? 'https://');
    if (!url) return;
    if (url.trim() === '') editor.chain().focus().unsetLink().run();
    else editor.chain().focus().setLink({ href: url }).run();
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

<div class="rte-root">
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

      <!-- Font family -->
      <select
        tabindex="-1"
        class="font-select"
        value={currentFont}
        onmousedown={() => { if (editor) savedSelection = { from: editor.state.selection.from, to: editor.state.selection.to }; }}
        onchange={applyFont}
        title="Font family"
      >
        {#each FONTS as f}
          <option value={f.value}>{f.label}</option>
        {/each}
      </select>

      <div class="rte-toolbar-sep"></div>

      <button
        tabindex="-1"
        class="toolbar-btn"
        class:active={isBullet}
        onmousedown={cmd(() => editor?.chain().focus().toggleBulletList().run())}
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
        onmousedown={cmd(() => editor?.chain().focus().toggleOrderedList().run())}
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
        onmousedown={cmd(addLink)}
        title="Insert link"
      >
        <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/>
          <path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/>
        </svg>
      </button>
    </div>

    <!-- ── Tiptap editor mount point ──────────────────────────────────────── -->
    <div class="rte-editor" bind:this={editorEl}></div>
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
    padding: 3px 6px;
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

  /* Editor area */
  .rte-editor {
    flex: 1;
    overflow-y: auto;
    padding: 10px 14px;
    color: var(--text-primary);
    font-size: var(--text-sm);
    line-height: var(--leading-relaxed);
    caret-color: var(--accent);
  }

  :global(.rte-editor .ProseMirror) {
    outline: none;
    min-height: 80px;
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

  :global(.rte-editor .ProseMirror ul),
  :global(.rte-editor .ProseMirror ol) {
    padding-left: 1.4em;
  }

  .rte-textarea {
    flex: 1;
    resize: none;
    background: transparent;
    border: none;
    outline: none;
    padding: 10px 14px;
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

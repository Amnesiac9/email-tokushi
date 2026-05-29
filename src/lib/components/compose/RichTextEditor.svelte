<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { Editor } from '@tiptap/core';
  import StarterKit from '@tiptap/starter-kit';
  import Link from '@tiptap/extension-link';
  import Placeholder from '@tiptap/extension-placeholder';
  import Underline from '@tiptap/extension-underline';

  let {
    onUpdate,
    plaintextMode = false,
    placeholder   = 'Write your reply…',
    disabled      = false,
    initialHtml   = '',
  }: {
    onUpdate:      (html: string, text: string) => void;
    plaintextMode?: boolean;
    placeholder?:  string;
    disabled?:     boolean;
    /** Pre-populated HTML content (used when restoring a saved draft). */
    initialHtml?:  string;
  } = $props();

  // ── Rich text (Tiptap) ────────────────────────────────────────────────────────
  let editorEl  = $state<HTMLDivElement | null>(null);
  let editor    = $state<Editor | null>(null);

  // Track active marks for toolbar button states
  let isBold      = $state(false);
  let isItalic    = $state(false);
  let isUnderline = $state(false);
  let isBullet    = $state(false);
  let isOrdered   = $state(false);

  function refreshActiveStates() {
    if (!editor) return;
    isBold      = editor.isActive('bold');
    isItalic    = editor.isActive('italic');
    isUnderline = editor.isActive('underline');
    isBullet    = editor.isActive('bulletList');
    isOrdered   = editor.isActive('orderedList');
  }

  onMount(() => {
    if (plaintextMode || !editorEl) return;

    editor = new Editor({
      element: editorEl,
      extensions: [
        StarterKit,
        Underline,
        Link.configure({ openOnClick: false, HTMLAttributes: { rel: 'noopener noreferrer' } }),
        Placeholder.configure({ placeholder }),
      ],
      content: initialHtml || '',
      editable: !disabled,
      onUpdate({ editor: e }) {
        onUpdate(e.getHTML(), e.getText());
      },
      onSelectionUpdate() {
        refreshActiveStates();
      },
      onTransaction() {
        refreshActiveStates();
      },
    });
  });

  onDestroy(() => {
    editor?.destroy();
    editor = null;
  });

  // ── Plain text fallback ───────────────────────────────────────────────────────
  let plainText = $state('');

  // Initialise from saved draft content in onMount so Svelte 5 doesn't warn
  // about prop references in $state() initializers.  The component is always
  // remounted via {#key} when the draft changes, so this is always correct.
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
      e.preventDefault();   // don't blur the editor
      action();
    };
  }

  function addLink() {
    if (!editor) return;
    const prev = editor.getAttributes('link').href as string | undefined;
    const url  = window.prompt('Enter URL', prev ?? 'https://');
    if (!url) return;
    if (url.trim() === '') {
      editor.chain().focus().unsetLink().run();
    } else {
      editor.chain().focus().setLink({ href: url }).run();
    }
  }
</script>

<div class="rte-root">
  {#if !plaintextMode}
    <!-- ── Formatting toolbar ──────────────────────────────────────────────── -->
    <div class="rte-toolbar">
      <button
        class="toolbar-btn"
        class:active={isBold}
        onmousedown={cmd(() => editor?.chain().focus().toggleBold().run())}
        title="Bold"
      >
        <strong>B</strong>
      </button>
      <button
        class="toolbar-btn"
        class:active={isItalic}
        onmousedown={cmd(() => editor?.chain().focus().toggleItalic().run())}
        title="Italic"
      >
        <em>I</em>
      </button>
      <button
        class="toolbar-btn"
        class:active={isUnderline}
        onmousedown={cmd(() => editor?.chain().focus().toggleUnderline().run())}
        title="Underline"
      >
        <span style="text-decoration:underline">U</span>
      </button>
      <div class="rte-toolbar-sep"></div>
      <button
        class="toolbar-btn"
        class:active={isBullet}
        onmousedown={cmd(() => editor?.chain().focus().toggleBulletList().run())}
        title="Bullet list"
      >
        <!-- bullet list icon -->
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
        class="toolbar-btn"
        class:active={isOrdered}
        onmousedown={cmd(() => editor?.chain().focus().toggleOrderedList().run())}
        title="Numbered list"
      >
        <!-- ordered list icon -->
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
        class="toolbar-btn"
        onmousedown={cmd(addLink)}
        title="Insert link"
      >
        <!-- link icon -->
        <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/>
          <path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/>
        </svg>
      </button>
    </div>

    <!-- ── Tiptap editor mount point ──────────────────────────────────────── -->
    <div class="rte-editor" bind:this={editorEl}></div>
  {:else}
    <!-- ── Plain text textarea ────────────────────────────────────────────── -->
    <textarea
      class="rte-textarea"
      {placeholder}
      {disabled}
      value={plainText}
      oninput={handlePlainInput}
    ></textarea>
  {/if}
</div>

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

  /* Inherit the global .toolbar-btn pattern but override scoping */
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

  .rte-editor {
    flex: 1;
    overflow-y: auto;
    padding: 10px 14px;
    color: var(--text-primary);
    font-size: var(--text-sm);
    line-height: var(--leading-relaxed);
    caret-color: var(--accent);
  }

  /* Tiptap injects a .ProseMirror element */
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

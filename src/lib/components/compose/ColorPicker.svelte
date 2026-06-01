<script lang="ts">
  import { onMount, onDestroy } from 'svelte';

  let {
    currentColor,
    onSelect,
    onclose,
    anchorEl,
  }: {
    currentColor: string | null;
    onSelect:     (color: string | null) => void;
    onclose:      () => void;
    anchorEl:     HTMLElement;
  } = $props();

  const PALETTE = [
    // neutral
    '#000000', '#3d3d3d', '#737373', '#adadad', '#ffffff',
    // warm
    '#c0392b', '#e67e22', '#f1c40f', '#d4ac0d', '#c8a882',
    // cool
    '#27ae60', '#2ecc71', '#2980b9', '#3498db', '#1abc9c',
    // vivid
    '#8e44ad', '#9b59b6', '#e91e63', '#ff5722', '#795548',
  ];

  let panelEl = $state<HTMLDivElement | null>(null);
  let pos     = $state({ top: 0, left: 0 });

  function reposition() {
    const rect = anchorEl.getBoundingClientRect();
    pos = { top: rect.bottom + 4, left: rect.left };
  }

  function onMousedown(e: MouseEvent) {
    if (panelEl && !panelEl.contains(e.target as Node) && e.target !== anchorEl) {
      onclose();
    }
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') onclose();
  }

  onMount(() => {
    reposition();
    document.addEventListener('mousedown', onMousedown);
    document.addEventListener('keydown', onKeydown);
  });

  onDestroy(() => {
    document.removeEventListener('mousedown', onMousedown);
    document.removeEventListener('keydown', onKeydown);
  });

  function pick(color: string) {
    if (color === currentColor) {
      onSelect(null);
    } else {
      onSelect(color);
    }
    onclose();
  }

  function clearColor() {
    onSelect(null);
    onclose();
  }
</script>

<div
  class="color-picker"
  bind:this={panelEl}
  style:top="{pos.top}px"
  style:left="{pos.left}px"
  role="dialog"
  aria-label="Text color picker"
>
  <!-- None swatch -->
  <button
    class="swatch swatch-none"
    class:active={!currentColor}
    onclick={clearColor}
    title="Remove color"
    type="button"
  >
    <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5">
      <line x1="18" y1="6" x2="6" y2="18"/>
      <line x1="6" y1="6" x2="18" y2="18"/>
    </svg>
  </button>

  <div class="swatch-sep"></div>

  <!-- Palette grid -->
  <div class="swatch-grid">
    {#each PALETTE as color}
      <button
        class="swatch"
        class:active={color.toLowerCase() === currentColor?.toLowerCase()}
        style:background={color}
        onclick={() => pick(color)}
        title={color}
        type="button"
      ></button>
    {/each}
  </div>
</div>

<style>
  .color-picker {
    position: fixed;
    z-index: 600;
    background: var(--bg-overlay);
    border: 1px solid var(--border-muted);
    border-radius: 7px;
    padding: 8px;
    box-shadow: var(--shadow-md), 0 8px 24px rgba(0,0,0,0.4);
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .swatch-sep {
    height: 1px;
    background: var(--border-subtle);
    margin: 0 -2px;
  }

  .swatch-grid {
    display: grid;
    grid-template-columns: repeat(5, 18px);
    gap: 4px;
  }

  .swatch {
    width: 18px;
    height: 18px;
    border-radius: 3px;
    border: 1px solid rgba(255,255,255,0.12);
    cursor: pointer;
    padding: 0;
    position: relative;
    transition: transform 80ms, outline 80ms;
    flex-shrink: 0;
  }

  .swatch:hover {
    transform: scale(1.15);
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .swatch.active {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .swatch-none {
    width: auto;
    height: 20px;
    background: transparent;
    border: 1px solid var(--border-muted);
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    font-family: var(--font-sans);
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 0 8px;
    border-radius: 4px;
    transition: background 80ms, color 80ms;
    white-space: nowrap;
  }

  .swatch-none::after {
    content: 'Remove color';
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .swatch-none:hover {
    background: var(--bg-inset);
    color: var(--text-secondary);
  }

  .swatch-none:hover::after { color: var(--text-secondary); }

  .swatch-none.active {
    outline: none;
    border-color: var(--accent-border);
    color: var(--accent);
  }

  .swatch-none.active::after { color: var(--accent); }
</style>

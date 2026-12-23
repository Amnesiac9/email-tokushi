<script lang="ts">
  import { tick } from 'svelte';
  import Icon from './Icon.svelte';
  import { contextMenu, type MenuItem } from '$lib/stores/contextMenu.svelte';
  import { colorPicker } from '$lib/stores/colorPicker.svelte';

  let el = $state<HTMLDivElement | null>(null);
  /** Position after keeping the menu inside the window. */
  let pos = $state<{ left: number; top: number } | null>(null);

  $effect(() => {
    const menu = contextMenu.menu;
    pos = null;
    if (!menu) return;
    tick().then(() => {
      if (!el || contextMenu.menu !== menu) return;
      const { width, height } = el.getBoundingClientRect();
      const left = Math.max(4, Math.min(menu.x, window.innerWidth - width - 4));
      const top = menu.y + height > window.innerHeight - 4 ? Math.max(4, menu.y - height) : menu.y;
      pos = { left, top };
      el.querySelector<HTMLButtonElement>('button:not(:disabled)')?.focus();
    });
  });

  function run(item: Extract<MenuItem, { action: () => void }>) {
    if (item.disabled) return;
    contextMenu.close();
    item.action();
  }

  function onKeydown(e: KeyboardEvent) {
    if (!contextMenu.menu) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      contextMenu.close();
      return;
    }
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault();
    const buttons = [...(el?.querySelectorAll<HTMLButtonElement>('button.menu-item:not(:disabled)') ?? [])];
    if (!buttons.length) return;
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    const next = e.key === 'ArrowDown' ? (at + 1) % buttons.length : (at - 1 + buttons.length) % buttons.length;
    buttons[next].focus();
  }

  function onPointerDown(e: PointerEvent) {
    if (contextMenu.menu && !el?.contains(e.target as Node)) contextMenu.close();
  }
</script>

<svelte:window
  onkeydowncapture={onKeydown}
  onpointerdowncapture={onPointerDown}
  onblur={() => contextMenu.close()}
  onresize={() => contextMenu.close()}
/>
<svelte:document onscrollcapture={() => contextMenu.close()} />

{#if contextMenu.menu}
  {@const menu = contextMenu.menu}
  <div
    bind:this={el}
    class="context-menu"
    role="menu"
    tabindex="-1"
    style:left="{pos?.left ?? menu.x}px"
    style:top="{pos?.top ?? menu.y}px"
    style:visibility={pos ? 'visible' : 'hidden'}
    oncontextmenu={(e) => e.preventDefault()}
  >
    {#each menu.items as item, i (i)}
      {#if item.kind === 'separator'}
        <div class="menu-sep" role="separator"></div>
      {:else if item.kind === 'header'}
        <div class="menu-header">{item.label}</div>
      {:else if item.kind === 'colors'}
        {@const custom = item.value !== null && !item.colors.includes(item.value) ? item.value : null}
        <div class="menu-colors" role="group" aria-label={item.label}>
          <span class="menu-colors-label">{item.label}</span>
          <div class="menu-swatches">
            <button
              type="button"
              class="swatch swatch-default"
              class:picked={item.value === null}
              title="Default"
              aria-label="Default color"
              onclick={() => { contextMenu.close(); item.pick(null); }}
            ></button>
            {#each item.colors as color (color)}
              <button
                type="button"
                class="swatch"
                class:picked={item.value === color}
                style:background={color}
                title={color}
                aria-label="Color {color}"
                onclick={() => { contextMenu.close(); item.pick(color); }}
              ></button>
            {/each}
            <button
              type="button"
              class="swatch swatch-custom"
              class:picked={custom !== null}
              style:--custom={custom}
              title="Custom color…"
              aria-label="Custom color"
              onclick={() => {
                const rect = el?.getBoundingClientRect();
                contextMenu.close();
                colorPicker.open({ x: rect?.left ?? menu.x, y: rect?.top ?? menu.y, current: item.value, pick: item.pick });
              }}
            ></button>
          </div>
        </div>
      {:else}
        <button
          type="button"
          class="menu-item"
          class:danger={item.danger}
          class:strong={item.strong}
          role="menuitem"
          disabled={item.disabled}
          onclick={() => run(item)}
        >
          <span class="menu-icon">
            {#if item.checked}
              <Icon name="check" size={13} />
            {:else if item.icon}
              <Icon name={item.icon} size={13} />
            {/if}
          </span>
          <span class="menu-label">{item.label}</span>
          {#if item.hint}<span class="menu-hint">{item.hint}</span>{/if}
        </button>
      {/if}
    {/each}
  </div>
{/if}

<style>
  .context-menu {
    position: fixed;
    z-index: 1000;
    min-width: 190px;
    max-width: 280px;
    padding: 4px;
    background: var(--bg-overlay);
    border: 1px solid var(--border-muted);
    border-radius: 7px;
    box-shadow: var(--shadow-md);
    font-size: var(--text-sm);
    outline: none;
  }

  .menu-item {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 5px 8px;
    border: none;
    border-radius: 4px;
    background: none;
    color: var(--text-primary);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .menu-item:hover:not(:disabled),
  .menu-item:focus-visible {
    background: var(--accent-dim);
    outline: none;
  }

  .menu-item:disabled {
    color: var(--text-disabled);
    cursor: default;
  }

  .menu-item.danger { color: var(--color-error); }
  .menu-item.danger:hover:not(:disabled) { background: color-mix(in srgb, var(--color-error) 14%, transparent); }

  .menu-item.strong { font-weight: 600; }

  .menu-icon {
    display: flex;
    justify-content: center;
    width: 14px;
    color: var(--text-secondary);
  }

  .menu-item.danger .menu-icon { color: inherit; }

  .menu-label {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .menu-hint {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .menu-sep {
    height: 1px;
    margin: 4px 2px;
    background: var(--border-subtle);
  }

  .menu-header {
    padding: 4px 8px 2px;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .menu-colors {
    padding: 4px 8px 6px;
  }

  .menu-colors-label {
    display: block;
    margin-bottom: 5px;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .menu-swatches {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
  }

  .swatch {
    width: 18px;
    height: 18px;
    padding: 0;
    border: 2px solid transparent;
    border-radius: 50%;
    cursor: pointer;
    box-shadow: inset 0 0 0 1px rgb(0 0 0 / 0.15);
  }

  .swatch:hover { transform: scale(1.12); }

  .swatch.picked { border-color: var(--text-primary); }

  .swatch-default {
    background: linear-gradient(135deg, var(--text-secondary) 0 45%, transparent 45% 55%, var(--text-secondary) 55%);
    background-color: var(--bg-elevated);
  }

  /* A custom color picked: that color in a rainbow ring; else the rainbow. */
  .swatch-custom {
    background:
      radial-gradient(circle, var(--custom, transparent) 0 42%, transparent 44%),
      conic-gradient(#e5484d, #f5a524, #f5e050, #46a758, #3e9ee8, #8e4ec6, #e5484d);
  }
</style>

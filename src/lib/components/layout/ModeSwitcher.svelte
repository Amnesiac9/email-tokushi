<script lang="ts">
  // The sidebar title ("Mailboxes" / "Calendar"): click it to switch (just
  // a title when the icon bar does the switching).
  import Icon from '../ui/Icon.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { uiStore, type AppMode } from '$lib/stores/ui.svelte';
  import { MODES, switchMode } from '$lib/appMode';

  let open = $state(false);
  let root = $state<HTMLDivElement | null>(null);

  const current = $derived(MODES.find(m => m.mode === uiStore.mode) ?? MODES[0]);

  function pick(mode: AppMode) {
    open = false;
    switchMode(mode);
  }

  function onWindowPointerDown(e: PointerEvent) {
    if (open && root && !root.contains(e.target as Node)) open = false;
  }

  function onKeydown(e: KeyboardEvent) {
    if (open && e.key === 'Escape') {
      e.stopPropagation();
      open = false;
    }
  }
</script>

<svelte:window onpointerdown={onWindowPointerDown} onkeydowncapture={onKeydown} />

<div class="mode-switcher" bind:this={root}>
  {#if settingsStore.general.modeSwitcher === 'rail'}
    <span class="switch-title static">{current.title}</span>
  {:else}
    <button
      class="switch-btn"
      class:open
      aria-haspopup="menu"
      aria-expanded={open}
      title="Switch between Mail and Calendar"
      onclick={() => (open = !open)}
    >
      <Icon name={current.icon} size={13} />
      <span class="switch-title">{current.title}</span>
      <span class="chevron"><Icon name="arrowDown" size={10} strokeWidth={2.5} /></span>
    </button>

    {#if open}
      <div class="switch-menu" role="menu">
        {#each MODES as m (m.mode)}
          <button
            class="switch-item"
            class:current={m.mode === uiStore.mode}
            role="menuitemradio"
            aria-checked={m.mode === uiStore.mode}
            onclick={() => pick(m.mode)}
          >
            <Icon name={m.icon} size={14} />
            <span class="item-label">{m.label}</span>
            <span class="item-hint">{m.key}</span>
          </button>
        {/each}
      </div>
    {/if}
  {/if}
</div>

<style>
  .mode-switcher {
    position: relative;
    min-width: 0;
  }

  .switch-btn {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 26px;
    margin-left: -6px;
    padding: 0 6px;
    border: none;
    border-radius: 5px;
    background: transparent;
    color: var(--text-tertiary);
    font: inherit;
    cursor: pointer;
    transition: background 80ms, color 80ms;
  }

  .switch-btn:hover,
  .switch-btn.open {
    background: var(--bg-overlay);
    color: var(--text-secondary);
  }

  .switch-title {
    font-size: calc(10px * var(--text-scale));
    font-weight: var(--weight-semibold);
    letter-spacing: 0.08em;
    text-transform: uppercase;
    white-space: nowrap;
  }

  .static {
    color: var(--text-tertiary);
  }

  .chevron {
    display: flex;
    opacity: 0.7;
    transition: transform 120ms;
  }

  .switch-btn.open .chevron {
    transform: rotate(180deg);
  }

  .switch-menu {
    position: absolute;
    top: calc(100% + 4px);
    left: -6px;
    z-index: 100;
    min-width: 180px;
    padding: 4px;
    background: var(--bg-overlay);
    border: 1px solid var(--border-muted);
    border-radius: 7px;
    box-shadow: var(--shadow-md);
    font-size: var(--text-sm);
  }

  .switch-item {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 6px 8px;
    border: none;
    border-radius: 4px;
    background: none;
    color: var(--text-secondary);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .switch-item:hover,
  .switch-item:focus-visible {
    background: var(--accent-dim);
    color: var(--text-primary);
    outline: none;
  }

  .switch-item.current {
    color: var(--accent);
  }

  .item-label {
    flex: 1;
  }

  .item-hint {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }
</style>

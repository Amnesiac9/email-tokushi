<script lang="ts">
  // Mail / Calendar switch down the left edge, as in Outlook.
  import Icon from '../ui/Icon.svelte';
  import { uiStore, type AppMode } from '$lib/stores/ui.svelte';
  import { calendarStore } from '$lib/stores/calendar.svelte';
  import type { IconName } from '../ui/icons';

  const modes: { mode: AppMode; label: string; icon: IconName; key: string }[] = [
    { mode: 'mail', label: 'Mail', icon: 'mail', key: 'Ctrl+1' },
    { mode: 'calendar', label: 'Calendar', icon: 'calendar', key: 'Ctrl+2' },
  ];

  function choose(mode: AppMode) {
    if (uiStore.mode === mode) return;
    uiStore.setMode(mode);
    if (mode === 'calendar') calendarStore.opened();
  }

  /** Ctrl+1 / Ctrl+2, as in Outlook. */
  function onKeydown(e: KeyboardEvent) {
    if (!(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey) return;
    const i = ['1', '2'].indexOf(e.key);
    if (i === -1) return;
    e.preventDefault();
    choose(modes[i].mode);
  }
</script>

<svelte:window onkeydown={onKeydown} />

<nav class="app-rail" aria-label="Switch between Mail and Calendar">
  {#each modes as m (m.mode)}
    <button
      class="rail-btn"
      class:active={uiStore.mode === m.mode}
      title="{m.label} ({m.key})"
      aria-label={m.label}
      aria-pressed={uiStore.mode === m.mode}
      onclick={() => choose(m.mode)}
    >
      <Icon name={m.icon} size={18} />
    </button>
  {/each}
</nav>

<style>
  .app-rail {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    padding: 10px 0;
    background: var(--bg-sidebar);
    border-right: 1px solid var(--border-subtle);
  }

  .rail-btn {
    position: relative;
    width: 36px;
    height: 36px;
    display: flex;
    align-items: center;
    justify-content: center;
    border: none;
    border-radius: 8px;
    background: transparent;
    color: var(--text-tertiary);
    cursor: pointer;
    transition: background 80ms, color 80ms;
  }

  .rail-btn:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .rail-btn.active {
    background: var(--accent-dim);
    color: var(--accent);
  }

  .rail-btn.active::before {
    content: '';
    position: absolute;
    left: -6px;
    top: 8px;
    bottom: 8px;
    width: 3px;
    border-radius: 2px;
    background: var(--accent);
  }
</style>

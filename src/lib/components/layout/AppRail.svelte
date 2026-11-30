<script lang="ts">
  // Mail / Calendar icons down the left edge (Settings → Appearance → Layout).
  import Icon from '../ui/Icon.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
  import { MODES, switchMode } from '$lib/appMode';
</script>

<nav class="app-rail" aria-label="Switch between Mail and Calendar">
  {#each MODES as m (m.mode)}
    <button
      class="rail-btn"
      class:active={uiStore.mode === m.mode}
      title="{m.label} ({m.key})"
      aria-label={m.label}
      aria-pressed={uiStore.mode === m.mode}
      onclick={() => switchMode(m.mode)}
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
    padding: 6px 0;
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

<script lang="ts">
  import { onMount } from 'svelte';
  import { api, type WindowSupport } from '$lib/api';
  import { settingsStore } from '$lib/stores/settings.svelte';

  let support = $state<WindowSupport | null>(null);
  onMount(() => {
    api.windowSupport().then(s => (support = s)).catch(e => console.error('Failed to read window support:', e));
  });

  const noTray = $derived(support !== null && !support.tray);
  const noMinimize = $derived(noTray || (support !== null && !support.minimize_detected));
</script>

<div class="panel">
  <h2 class="panel-title">Window &amp; tray</h2>

  <section class="setting-group">
    <h3 class="group-title">Running in the background</h3>
    {#if noTray}
      <p class="group-desc">There's no tray icon on this desktop, so closing the window quits Tokushi.</p>
    {/if}
    <div class="setting-row" class:disabled={noTray}>
      <div class="setting-info">
        <span class="setting-label">Close to the tray</span>
        <span class="setting-desc">
          Closing the window keeps Tokushi running in the tray, so mail keeps syncing. Quit from the tray
          icon's menu or with Ctrl+Q.
        </span>
      </div>
      <div class="setting-control">
        <label class="settings-toggle">
          <input
            type="checkbox"
            checked={settingsStore.general.closeToTray}
            disabled={noTray}
            onchange={(e) => settingsStore.setGeneral({ closeToTray: (e.target as HTMLInputElement).checked })}
          />
          <span class="settings-toggle-track"></span>
        </label>
      </div>
    </div>
    <div class="setting-row" class:disabled={noMinimize}>
      <div class="setting-info">
        <span class="setting-label">Minimize to the tray</span>
        <span class="setting-desc">
          {#if support && !support.minimize_detected}
            Not available here: on Wayland, apps aren't told when their window is minimized.
          {:else}
            Minimizing the window hides it in the tray instead of the taskbar.
          {/if}
        </span>
      </div>
      <div class="setting-control">
        <label class="settings-toggle">
          <input
            type="checkbox"
            checked={settingsStore.general.minimizeToTray && !noMinimize}
            disabled={noMinimize}
            onchange={(e) => settingsStore.setGeneral({ minimizeToTray: (e.target as HTMLInputElement).checked })}
          />
          <span class="settings-toggle-track"></span>
        </label>
      </div>
    </div>
  </section>
</div>

<!-- The shared styles include controls this panel doesn't use. -->
<!-- svelte-ignore css_unused_selector -->
<style>
  @import '../settings-shared.css';

  .setting-row.disabled {
    opacity: 0.45;
  }

  .setting-row.disabled .setting-control {
    pointer-events: none;
  }
</style>

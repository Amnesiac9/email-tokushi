<script lang="ts">
  import AppShell from '$lib/components/layout/AppShell.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { api } from '$lib/api';

  // What closing / minimizing the window does (the backend handles the window).
  $effect(() => {
    const { closeToTray, minimizeToTray } = settingsStore.general;
    api.setWindowBehavior(closeToTray, minimizeToTray).catch(e => console.error('Failed to set window behaviour:', e));
  });

  /** Ctrl+Q quits, even when closing the window only hides it in the tray. */
  function onKeydown(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'q') {
      e.preventDefault();
      api.quitApp().catch(err => console.error('Failed to quit:', err));
    }
  }

  // Palette switch: app.css keys the light colours off `data-theme`.
  $effect(() => {
    document.documentElement.dataset.theme = settingsStore.appDark ? 'dark' : 'light';
  });
</script>

<svelte:window onkeydown={onKeydown} />

<AppShell />

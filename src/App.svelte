<script lang="ts">
  import AppShell from '$lib/components/layout/AppShell.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';

  // Palette switch: app.css keys the light colours off `data-theme`.
  $effect(() => {
    document.documentElement.dataset.theme = settingsStore.appDark ? 'dark' : 'light';
  });
</script>

<AppShell />

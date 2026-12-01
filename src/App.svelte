<script lang="ts">
  import AppShell from '$lib/components/layout/AppShell.svelte';
  import { settingsStore, TEXT_SCALES } from '$lib/stores/settings.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { api } from '$lib/api';
  import { DEFAULT_THEME } from '$lib/themes';

  // What closing / minimizing the window does (the backend handles the window).
  $effect(() => {
    const { closeToTray, minimizeToTray } = settingsStore.general;
    api.setWindowBehavior(closeToTray, minimizeToTray).catch(e => console.error('Failed to set window behaviour:', e));
  });

  // Windows title bar in Tokushi's mode (System: Windows' own setting).
  $effect(() => {
    const dark = settingsStore.general.appTheme === 'system' ? null : settingsStore.appDark;
    api.setWindowTheme(dark).catch(e => console.error('Failed to set the title bar theme:', e));
  });

  // Text size: app.css scales every font size by `--text-scale`.
  $effect(() => {
    document.documentElement.style.setProperty('--text-scale', String(settingsStore.general.textScale));
  });

  // Dot on the tray icon (the backend sees new mail arrive and the window come to the front).
  $effect(() => {
    const { trayUnread, trayDot } = settingsStore.general;
    api
      .setTrayUnread(folderStore.notifyUnread, trayUnread ? trayDot : 'off')
      .catch(e => console.error('Failed to update the tray icon:', e));
  });

  /** Step through the text sizes (Ctrl+= / Ctrl+-); Ctrl+0 resets. */
  function stepScale(step: -1 | 0 | 1) {
    const i = TEXT_SCALES.findIndex(s => s.value === settingsStore.general.textScale);
    const next = step === 0 ? 0 : Math.min(TEXT_SCALES.length - 1, Math.max(0, i + step));
    if (TEXT_SCALES[next].value !== settingsStore.general.textScale) {
      settingsStore.setGeneral({ textScale: TEXT_SCALES[next].value });
    }
  }

  /**
   * Ctrl+Q quits, even when closing the window only hides it in the tray.
   * Ctrl+= / Ctrl+- / Ctrl+0 change the text size.
   */
  function onKeydown(e: KeyboardEvent) {
    if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
    const key = e.key.toLowerCase();
    if (!e.shiftKey && key === 'q') {
      e.preventDefault();
      api.quitApp().catch(err => console.error('Failed to quit:', err));
    } else if (key === '=' || key === '+') {
      e.preventDefault();
      stepScale(1);
    } else if (key === '-' || key === '_') {
      e.preventDefault();
      stepScale(-1);
    } else if (!e.shiftKey && key === '0') {
      e.preventDefault();
      stepScale(0);
    }
  }

  // Palette switch: app.css keys the light colours off `data-theme` and the
  // colour theme off `data-tint` (none for the default, Washi).
  $effect(() => {
    const root = document.documentElement;
    root.dataset.theme = settingsStore.appDark ? 'dark' : 'light';
    const tint = settingsStore.general.colorTheme;
    if (tint === DEFAULT_THEME) delete root.dataset.tint;
    else root.dataset.tint = tint;
    // index.html paints this before the app loads next time.
    root.style.background = '';
    try {
      localStorage.setItem('tokushi.paint', getComputedStyle(root).getPropertyValue('--bg-base').trim());
    } catch { /* first paint just uses the default */ }
  });
</script>

<svelte:window onkeydown={onKeydown} />

<AppShell />

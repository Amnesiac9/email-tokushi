<script lang="ts">
  import SettingsNav from './SettingsNav.svelte';
  import AccountSettingsPanel from './AccountSettingsPanel.svelte';
  import ReadingPanel from './panels/ReadingPanel.svelte';
  import ComposingPanel from './panels/ComposingPanel.svelte';
  import NotificationsPanel from './panels/NotificationsPanel.svelte';
  import AppearancePanel from './panels/AppearancePanel.svelte';
  import WindowPanel from './panels/WindowPanel.svelte';
  import AccountsPanel from './panels/AccountsPanel.svelte';
  import UpdatesPanel from './panels/UpdatesPanel.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';

  const nav = $derived(uiStore.settingsNav);
  let content = $state<HTMLDivElement>();

  // Each tab opens at its top, not where the last one was scrolled to (with
  // the UI size above 100%, WebKitGTK wouldn't clamp it to a shorter tab).
  $effect(() => {
    void nav;
    if (content) content.scrollTop = 0;
  });

  function onKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') uiStore.closeSettings();
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div
  class="settings-overlay"
  role="presentation"
  onclick={(e) => { if (e.target === e.currentTarget) uiStore.closeSettings(); }}
>
  <div class="settings-window">
    <!-- Top bar -->
    <div class="settings-topbar">
      <span class="settings-title">Settings</span>
      <button class="close-btn" onclick={() => uiStore.closeSettings()} title="Close settings">
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5">
          <line x1="18" y1="6"  x2="6"  y2="18"/>
          <line x1="6"  y1="6"  x2="18" y2="18"/>
        </svg>
      </button>
    </div>

    <!-- Body: nav + content -->
    <div class="settings-body">
      <SettingsNav />
      <div class="settings-content" bind:this={content}>
        {#if nav.type === 'account'}
          {#key nav.accountId}
            <AccountSettingsPanel accountId={nav.accountId} />
          {/key}
        {:else if nav.category === 'reading'}
          <ReadingPanel />
        {:else if nav.category === 'composing'}
          <ComposingPanel />
        {:else if nav.category === 'notifications'}
          <NotificationsPanel />
        {:else if nav.category === 'appearance'}
          <AppearancePanel />
        {:else if nav.category === 'window'}
          <WindowPanel />
        {:else if nav.category === 'accounts'}
          <AccountsPanel />
        {:else if nav.category === 'updates'}
          <UpdatesPanel />
        {/if}
      </div>
    </div>
  </div>
</div>

<style>
  .settings-overlay {
    position: fixed;
    inset: 0;
    background: var(--backdrop);
    backdrop-filter: blur(2px);
    z-index: 500;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 24px;
  }

  .settings-window {
    width: 100%;
    max-width: 860px;
    height: 100%;
    max-height: 640px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-muted);
    border-radius: 10px;
    box-shadow: var(--shadow-md), 0 24px 64px rgba(0, 0, 0, 0.5);
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .settings-topbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0 16px 0 20px;
    height: 44px;
    border-bottom: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }

  .settings-title {
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
    color: var(--text-primary);
    letter-spacing: var(--tracking-tight);
  }

  .close-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border: none;
    border-radius: 5px;
    background: transparent;
    color: var(--text-tertiary);
    cursor: pointer;
    padding: 0;
    transition: background 80ms, color 80ms;
  }

  .close-btn:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .settings-body {
    display: flex;
    flex: 1;
    overflow: hidden;
  }

  .settings-content {
    flex: 1;
    overflow-y: auto;
    background: var(--bg-surface);
  }
</style>

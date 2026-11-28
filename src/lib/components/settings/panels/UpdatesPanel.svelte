<script lang="ts">
  import { api } from '$lib/api';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { updateStore } from '$lib/stores/updates.svelte';

  const RELEASES = 'https://github.com/Amnesiac9/email-tokushi/releases';

  const status = $derived.by(() => {
    if (updateStore.installing) {
      const p = updateStore.progress;
      return p === null ? 'Installing the update…' : `Downloading the update… ${Math.round(p * 100)}%`;
    }
    if (updateStore.checking) return 'Checking for updates…';
    if (updateStore.installError) return `Couldn't install the update: ${updateStore.installError}`;
    if (updateStore.checkError) return `Couldn't check for updates: ${updateStore.checkError}`;
    if (updateStore.available) return `Tokushi ${updateStore.available.version} is available.`;
    if (updateStore.lastChecked) return 'Tokushi is up to date.';
    return '';
  });

  const failed = $derived(
    !updateStore.checking && !updateStore.installing && !!(updateStore.installError || updateStore.checkError),
  );

  function openReleases() {
    const v = updateStore.available?.version;
    api.openLink(v ? `${RELEASES}/tag/v${v}` : RELEASES).catch(e => console.error('Failed to open the release page:', e));
  }
</script>

<div class="panel">
  <h2 class="panel-title">Updates</h2>

  <section class="setting-group">
    <h3 class="group-title">Version</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Tokushi {updateStore.version}</span>
        <span class="setting-desc" class:error={failed} role="status">
          {status}
          {#if updateStore.available && !updateStore.installing}
            <button type="button" class="link-btn" onclick={openReleases}>What's new</button>
          {/if}
        </span>
      </div>
      <div class="setting-control">
        {#if updateStore.available}
          <button type="button" class="action-btn primary" disabled={updateStore.installing} onclick={() => updateStore.install()}>
            Update and restart
          </button>
        {:else}
          <button type="button" class="action-btn" disabled={updateStore.checking} onclick={() => updateStore.check()}>
            Check for updates
          </button>
        {/if}
      </div>
    </div>
  </section>

  <section class="setting-group">
    <h3 class="group-title">Automatic checks</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Check for updates automatically</span>
        <span class="setting-desc">
          Looks for a new release on GitHub when Tokushi starts and once a day. Updates install only when you
          choose.
        </span>
      </div>
      <div class="setting-control">
        <label class="settings-toggle">
          <input
            type="checkbox"
            checked={settingsStore.general.autoUpdate}
            onchange={(e) => settingsStore.setGeneral({ autoUpdate: (e.target as HTMLInputElement).checked })}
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

  .setting-desc.error {
    color: var(--color-error);
  }

  .link-btn {
    border: none;
    background: none;
    padding: 0;
    margin-left: 4px;
    color: var(--accent);
    font: inherit;
    cursor: pointer;
  }

  .link-btn:hover {
    text-decoration: underline;
  }

  .action-btn {
    padding: 6px 14px;
    border-radius: 5px;
    background: var(--bg-overlay);
    border: 1px solid var(--border-muted);
    color: var(--text-secondary);
    font-size: var(--text-sm);
    font-family: var(--font-sans);
    cursor: pointer;
    transition: background 80ms, color 80ms, border-color 80ms;
    white-space: nowrap;
  }

  .action-btn:hover:not(:disabled) {
    background: var(--bg-elevated);
    color: var(--text-primary);
    border-color: var(--border-subtle);
  }

  .action-btn.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent);
  }

  .action-btn.primary:hover:not(:disabled) {
    background: var(--accent);
    color: var(--on-accent);
    filter: brightness(1.08);
  }

  .action-btn:disabled {
    opacity: 0.6;
    cursor: default;
  }
</style>

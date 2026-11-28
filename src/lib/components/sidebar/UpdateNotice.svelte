<script lang="ts">
  import { updateStore } from '$lib/stores/updates.svelte';

  const progress = $derived(updateStore.progress);
</script>

{#if updateStore.showNotice && updateStore.available}
  <div class="update-notice" role="status">
    {#if updateStore.installing}
      <span class="notice-text">
        {progress === null ? 'Installing the update…' : `Downloading the update… ${Math.round(progress * 100)}%`}
      </span>
      <div class="notice-bar"><div class="notice-fill" style:width="{(progress ?? 1) * 100}%"></div></div>
    {:else}
      <span class="notice-text">
        {#if updateStore.installError}
          Couldn't install the update: {updateStore.installError}
        {:else}
          Tokushi {updateStore.available.version} is available.
        {/if}
      </span>
      <div class="notice-actions">
        <button type="button" class="notice-btn primary" onclick={() => updateStore.install()}>
          {updateStore.installError ? 'Try again' : 'Update and restart'}
        </button>
        <button type="button" class="notice-btn" onclick={() => updateStore.dismiss()}>Later</button>
      </div>
    {/if}
  </div>
{/if}

<style>
  .update-notice {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-bottom: 8px;
    padding: 10px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-overlay);
    font-size: var(--text-xs);
    color: var(--text-primary);
  }

  .notice-text {
    line-height: 1.4;
    overflow-wrap: anywhere;
  }

  .notice-actions {
    display: flex;
    gap: 6px;
  }

  .notice-btn {
    padding: 4px 10px;
    border-radius: 4px;
    border: 1px solid var(--border-muted);
    background: transparent;
    color: var(--text-secondary);
    font: inherit;
    cursor: pointer;
  }

  .notice-btn:hover {
    background: var(--bg-elevated);
    color: var(--text-primary);
  }

  .notice-btn.primary {
    border-color: transparent;
    background: var(--accent-dim);
    color: var(--accent);
    font-weight: var(--weight-semibold);
  }

  .notice-btn.primary:hover {
    background: var(--accent);
    color: var(--on-accent);
  }

  .notice-bar {
    height: 4px;
    border-radius: 2px;
    background: var(--border-subtle);
    overflow: hidden;
  }

  .notice-fill {
    height: 100%;
    background: var(--accent);
    transition: width 120ms linear;
  }
</style>

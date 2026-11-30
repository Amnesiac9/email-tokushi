<script lang="ts">
  // The bottom of the mail and calendar sidebars: update notice, Settings,
  // Add account.
  import UpdateNotice from '../sidebar/UpdateNotice.svelte';
  import Icon from '../ui/Icon.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
</script>

<div class="sidebar-footer">
  <UpdateNotice />
  <div class="footer-actions">
    <button class="settings-cog-btn" title="Settings" aria-label="Settings" onclick={() => uiStore.openSettings()}>
      <Icon name="settings" size={14} />
    </button>
    <button class="add-account-btn" type="button" onclick={() => uiStore.openAddAccount()}>
      <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
        <path d="M12 5v14M5 12h14" />
      </svg>
      Add account
    </button>
  </div>
</div>

<style>
  .sidebar-footer {
    padding: 8px;
    border-top: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }

  .footer-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .settings-cog-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    width: 32px;
    height: 32px;
    padding: 0;
    border-radius: 6px;
    border: 1px solid var(--border-muted);
    background: transparent;
    color: var(--text-tertiary);
    cursor: pointer;
    transition: background 80ms, color 80ms;
  }

  .settings-cog-btn:hover {
    background: var(--bg-overlay);
    color: var(--text-secondary);
  }

  .add-account-btn {
    flex: 1;
    padding: 7px 10px;
    border-radius: 6px;
    border: 1px solid var(--border-muted);
    background: transparent;
    color: var(--text-secondary);
    font-size: var(--text-sm);
    cursor: pointer;
    font-family: inherit;
    display: flex;
    align-items: center;
    gap: 6px;
    justify-content: center;
    transition: background 80ms, color 80ms;
  }

  .add-account-btn:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }
</style>

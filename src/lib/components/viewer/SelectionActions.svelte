<script lang="ts">
  // Actions on the selected rows: in the reading pane, or above the list
  // with the reading pane set to Fill.
  import Icon from '$lib/components/ui/Icon.svelte';
  import { reportItems } from '$lib/messageActions';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';

  /** Report junk / phishing (or Not junk) for the selected rows. */
  function openReportMenu(e: MouseEvent) {
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    contextMenu.open(
      new MouseEvent('contextmenu', { clientX: rect.left, clientY: rect.bottom + 4 }),
      reportItems(messageStore.selectedIds()),
    );
  }
</script>

<div class="selection-actions">
  <button type="button" class="toolbar-btn" onclick={() => messageStore.setReadMany(messageStore.selectedIds(), true)}>
    Mark as read
  </button>
  <button type="button" class="toolbar-btn" onclick={() => messageStore.setReadMany(messageStore.selectedIds(), false)}>
    Mark as unread
  </button>
  <button type="button" class="toolbar-btn" onclick={openReportMenu}>
    <Icon name="shield" size={13} />
    <span>Report</span>
  </button>
  <button type="button" class="toolbar-btn toolbar-btn-delete" onclick={() => messageStore.removeSelected()} title="Delete (Del)">
    <Icon name="trash" size={13} />
    <span>Delete</span>
  </button>
</div>

<style>
  .selection-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .toolbar-btn {
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 3px 8px;
    border: 1px solid var(--border-subtle);
    border-radius: 4px;
    background: transparent;
    color: var(--text-secondary);
    font-size: var(--text-xs);
    cursor: pointer;
    line-height: 1;
    transition: background 0.1s, color 0.1s;
  }

  .toolbar-btn:hover {
    background: var(--bg-hover, var(--bg-overlay));
    color: var(--text-primary);
  }

  .toolbar-btn-delete:hover {
    color: var(--color-error, #d4614e);
  }
</style>

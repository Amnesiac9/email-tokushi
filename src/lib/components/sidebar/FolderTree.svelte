<script lang="ts">
  import FolderItem from './FolderItem.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';

  async function selectFolder(folderName: string) {
    if (!accountStore.activeAccountId) return;
    folderStore.setActive(folderName);
    messageStore.clear();
    await messageStore.load(accountStore.activeAccountId, folderName);
  }
</script>

<div style="overflow-y:auto;flex:1;padding:4px 0 8px">
  {#if folderStore.loading}
    <div class="folder-item" style="opacity:0.4">Loading...</div>
  {:else if folderStore.error}
    <div style="padding:12px;font-size:var(--text-xs);color:var(--color-error);word-break:break-word">
      {folderStore.error}
    </div>
  {:else if folderStore.folders.length === 0}
    <div style="padding:20px 12px;font-size:var(--text-xs);color:var(--text-tertiary);text-align:center">
      No folders
    </div>
  {:else}
    <div class="folder-section-label">Folders</div>
    {#each folderStore.folders as folder (folder.name)}
      <FolderItem
        {folder}
        active={folderStore.activeFolder === folder.name}
        onclick={() => selectFolder(folder.name)}
      />
    {/each}
  {/if}
</div>

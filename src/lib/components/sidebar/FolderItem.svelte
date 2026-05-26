<script lang="ts">
  import type { Folder } from '$lib/utils/tauri';

  let {
    folder,
    active = false,
    onclick,
  }: {
    folder: Folder;
    active?: boolean;
    onclick?: () => void;
  } = $props();

  const SPECIAL_ICONS: Record<string, string> = {
    Inbox:     '📥',
    Sent:      '📤',
    Drafts:    '✏️',
    Trash:     '🗑️',
    Junk:      '🚫',
    Archive:   '📦',
    Starred:   '⭐',
  };

  const label = $derived(folder.name.split(folder.delimiter ?? '/').pop() ?? folder.name);
  const icon = $derived(SPECIAL_ICONS[folder.special_use ?? ''] ?? SPECIAL_ICONS[label] ?? '📁');
</script>

<button
  class="folder-item"
  class:active
  {onclick}
  type="button"
>
  <span style="font-size:13px;line-height:1;flex-shrink:0">{icon}</span>
  <span style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap;flex:1">{label}</span>
</button>

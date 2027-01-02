<script lang="ts">
  import type { MessageSummary } from '$lib/api';
  import Icon from '$lib/components/ui/Icon.svelte';
  import TagPopover from '$lib/components/message-list/TagPopover.svelte';
  import { VIEWER_ACTIONS, type ViewerActionId } from '$lib/viewerActions';
  import { actionLabel, inJunk, reportItems, runAction } from '$lib/messageActions';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { draftStore } from '$lib/stores/draft.svelte';
  import { contextMenu, type MenuItem } from '$lib/stores/contextMenu.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';

  /** The reading pane's actions: the chosen ones on the bar, the rest under "More". */
  let { message }: { message: MessageSummary } = $props();

  /** A draft (in Drafts): Continue editing takes the place of Reply, Reply all and Forward. */
  const isDraft = $derived(folderStore.findSpecial(message.account_id, 'Drafts')?.id === message.folder_id);
  const REPLIES: ViewerActionId[] = ['reply', 'replyAll', 'forward'];
  const offered = $derived(VIEWER_ACTIONS.filter(a => !(isDraft && REPLIES.includes(a.id))));

  const shown = $derived(
    settingsStore.general.viewerActions
      .map(id => offered.find(a => a.id === id))
      .filter((a): a is (typeof VIEWER_ACTIONS)[number] => !!a)
  );
  const hidden = $derived(offered.filter(a => !settingsStore.general.viewerActions.includes(a.id)));

  const flags = $derived(messageFlagsStore.getFlags(message.id));
  const replyDraft = $derived(draftStore.drafts.find(d => d.replyToId === message.id && d.kind === 'reply'));

  /** Toggles that are on (shown highlighted). */
  function isOn(id: ViewerActionId): boolean {
    return (id === 'flag' && flags.flagState === 'flagged') || (id === 'pin' && flags.isPinned)
      || (id === 'tag' && flags.tags.length > 0);
  }

  let tagAnchor = $state<HTMLElement | null>(null);

  /** Open a menu under a button. */
  function menuAt(button: HTMLElement, items: MenuItem[]) {
    const rect = button.getBoundingClientRect();
    contextMenu.open(new MouseEvent('contextmenu', { clientX: rect.left, clientY: rect.bottom + 4 }), items);
  }

  function run(id: ViewerActionId, button?: HTMLElement | null) {
    if (id === 'tag') {
      // The Tag button opens and closes it.
      const anchor = button ?? moreBtn;
      tagAnchor = tagAnchor === anchor ? null : anchor;
      return;
    }
    if (id === 'report') {
      // In Junk there's one choice, so the button is it.
      if (inJunk(message)) {
        messageStore.report([message.id], 'not_junk');
        return;
      }
      const anchor = button ?? moreBtn;
      if (anchor) menuAt(anchor, reportItems([message.id]));
      return;
    }
    runAction(id, message);
  }

  let moreBtn = $state<HTMLButtonElement | null>(null);

  function openMore(e: MouseEvent) {
    // Tags opened from here close (More's own menu takes its place).
    if (tagAnchor === moreBtn) tagAnchor = null;
    // Report has its own choices: list them here instead of a submenu.
    const items: MenuItem[] = hidden.flatMap((a): MenuItem[] => a.id === 'report'
      ? reportItems([message.id])
      : [{
          label: actionLabel(a.id, message),
          icon: a.icon,
          danger: a.id === 'delete',
          hint: a.id === 'print' ? 'Ctrl+P' : undefined,
          action: () => run(a.id, moreBtn),
        }]);
    items.push(
      { kind: 'separator' },
      {
        label: 'Customize toolbar…',
        icon: 'settings',
        action: () => uiStore.openSettings({ type: 'general', category: 'reading' }),
      },
    );
    menuAt(e.currentTarget as HTMLElement, items);
  }
</script>

<div class="action-bar" role="toolbar" aria-label="Message actions">
  {#if isDraft}
    <button
      type="button"
      class="action-btn wide draft"
      title="Continue editing this draft"
      onclick={() => draftStore.editServerDraft(message)}
    >
      <Icon name="draft" size={13} />
      <span>Continue editing</span>
    </button>
  {/if}
  {#each shown as action (action.id)}
    {@const label = action.id === 'reply' && replyDraft ? 'Edit draft' : actionLabel(action.id, message)}
    <button
      type="button"
      class="action-btn"
      class:wide={action.wide}
      class:on={isOn(action.id)}
      class:danger={action.id === 'delete'}
      class:draft={action.id === 'reply' && !!replyDraft}
      title={action.id === 'delete' ? 'Delete (Del)' : action.id === 'print' ? 'Print (Ctrl+P)' : label}
      aria-label={label}
      onclick={(e) => run(action.id, e.currentTarget)}
    >
      <Icon name={action.id === 'reply' && replyDraft ? 'draft' : action.id === 'report' && inJunk(message) ? 'inbox' : action.icon} size={13} />
      {#if action.wide}<span>{label}</span>{/if}
    </button>
  {/each}
  <button
    type="button"
    class="action-btn"
    bind:this={moreBtn}
    title="More actions"
    aria-label="More actions"
    onclick={openMore}
  >
    <Icon name="more" size={14} />
  </button>
</div>

{#if tagAnchor}
  <TagPopover targets={[{ id: message.id, accountId: message.account_id }]} anchorEl={tagAnchor} onclose={() => (tagAnchor = null)} />
{/if}

<style>
  .action-bar {
    display: flex;
    align-items: center;
    gap: 2px;
    min-width: 0;
    flex-wrap: wrap;
  }

  .action-btn {
    display: flex;
    align-items: center;
    gap: 5px;
    height: 26px;
    padding: 0 7px;
    border: 1px solid transparent;
    border-radius: 4px;
    background: transparent;
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--text-xs);
    cursor: pointer;
    white-space: nowrap;
    transition: background 80ms, color 80ms, border-color 80ms;
  }

  .action-btn:hover {
    background: var(--bg-overlay);
    border-color: var(--border-subtle);
    color: var(--text-primary);
  }

  .action-btn.wide {
    border-color: var(--border-subtle);
  }

  .action-btn.on { color: var(--accent); }

  .action-btn.draft {
    color: var(--accent);
    border-color: var(--accent-border);
    background: var(--accent-dim);
  }

  .action-btn.danger:hover {
    color: var(--color-error);
    background: color-mix(in srgb, var(--color-error) 12%, transparent);
  }
</style>

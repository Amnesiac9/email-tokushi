<script lang="ts">
  import PaneResizer from './PaneResizer.svelte';
  import CalendarPage from '../calendar/CalendarPage.svelte';
  import { calendarStore } from '$lib/stores/calendar.svelte';
  import { modeShortcut } from '$lib/appMode';
  import AppRail from './AppRail.svelte';
  import AccountSidebar from '../sidebar/AccountSidebar.svelte';
  import MessageList from '../message-list/MessageList.svelte';
  import MessageViewer from '../viewer/MessageViewer.svelte';
  import SettingsPage from '../settings/SettingsPage.svelte';
  import ContextMenu from '../ui/ContextMenu.svelte';
  import TagPopover from '../message-list/TagPopover.svelte';
  import { tagPopover } from '$lib/stores/tagPopover.svelte';
  import { fileDropStore } from '$lib/stores/fileDrop.svelte';
  import LinkWarning from '../ui/LinkWarning.svelte';
  import FolderDialog from '../sidebar/FolderDialog.svelte';
  import ColorPickerHost from '../ui/ColorPickerHost.svelte';
  import AnswerDialog from '../calendar/AnswerDialog.svelte';
  import ImportDialog from '../calendar/ImportDialog.svelte';
  import { importStore } from '$lib/stores/importEvents.svelte';
  import ReminderStack from '../calendar/ReminderStack.svelte';
  import OutboxToasts from '../compose/OutboxToasts.svelte';
  import AddAccountModal from '../accounts/AddAccountModal.svelte';
  import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';
  import { reminderStore } from '$lib/stores/reminders.svelte';
  import { outboxStore } from '$lib/stores/outbox.svelte';
  import { eventEditor } from '$lib/stores/eventEditor.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { draftStore } from '$lib/stores/draft.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { syncStore } from '$lib/stores/sync.svelte';
  import { onMount } from 'svelte';
  import { api, type Account, type OpenRequest } from '$lib/api';
  import { openFolder } from '../sidebar/openFolder';

  /** A new account (from the sidebar or Settings): start showing it. */
  async function onAccountAdded(account: Account) {
    uiStore.closeAddAccount();
    accountStore.addAccount(account);
    await syncStore.addAccount(account.id);
    if (account.use_mail) {
      await folderStore.load(account.id);
      messageFlagsStore.loadServerTagDefs(account.id);
    }
    if (account.use_calendar) calendarStore.reload().catch(e => console.error('Calendars failed to load:', e));
  }

  // An event form opened from mail (Add to calendar) goes back there when it
  // closes, unless you've since left the calendar yourself.
  $effect(() => {
    if (uiStore.mode !== 'calendar' && eventEditor.form?.returnTo) eventEditor.form.returnTo = undefined;
  });

  onMount(async () => {
    fileDropStore.start();
    await accountStore.load();
    if (accountStore.accounts.length > 0) {
      settingsStore.init((accountStore.mailAccounts[0] ?? accountStore.accounts[0]).id);
    }
    // Always subscribe, so accounts added later still get live sync updates.
    await syncStore.init(accountStore.accounts.map(a => a.id));
    calendarStore.init().catch(e => console.error('Failed to load calendars:', e));
    reminderStore.init().catch(e => console.error('Failed to follow reminders:', e));
    outboxStore.init().catch(e => console.error('Failed to follow the outbox:', e));

    // Sync wrote new mail / deletions / flag changes to the cache: re-read the
    // visible list from there (no network round-trip).
    let pending: ReturnType<typeof setTimeout> | null = null;
    const draftChecks = new Map<string, ReturnType<typeof setTimeout>>();
    syncStore.onFolderChanged(({ account_id, folder_id }) => {
      folderStore.refreshCountsSoon(account_id);
      // A draft sent or deleted in another app leaves Drafts: drop it here too.
      if (!draftChecks.has(account_id)) {
        draftChecks.set(account_id, setTimeout(() => {
          draftChecks.delete(account_id);
          draftStore.refreshForAccount(account_id);
        }, 2000));
      }
      if (!messageStore.shows(account_id, folder_id)) return;
      // Coalesce bursts (initial sync announces every batch).
      if (pending) return;
      pending = setTimeout(() => {
        pending = null;
        messageStore.refresh(account_id, folder_id);
      }, 300);
    });
  });

  /** A clicked notification: its folder (All Inboxes stays if it's there), then the message; a reminder: its day. */
  async function openFromNotification({ account_id, folder_id, message_id, event_start }: OpenRequest) {
    uiStore.closeSettings();
    if (event_start) {
      uiStore.setMode('calendar');
      calendarStore.opened();
      const [y, m, d] = event_start.split('-').map(Number);
      calendarStore.goTo(event_start.length === 10 ? new Date(y, m - 1, d) : new Date(event_start));
      return;
    }
    uiStore.setMode('mail');
    if (messageStore.shows(account_id, folder_id)) await messageStore.refresh(account_id, folder_id);
    else await openFolder(account_id, folder_id);
    if (message_id !== null) {
      uiStore.openReading();
      await messageStore.select(message_id);
    }
  }

  // ── Reading pane set to Fill: the list fills the window, a message opens over it ──
  /** What the reading pane would show is on screen, over the list. */
  const overList = $derived(
    uiStore.listOnly && (
      (draftStore.composeOpen && draftStore.activeDraft?.replyToId === null)
      || (!messageStore.multiSelected && (uiStore.readingOpen || draftStore.composeOpen))
    ),
  );

  // Nothing left to show (the folder changed, the last message went): back to the list.
  $effect(() => {
    if (uiStore.readingOpen && (!uiStore.listOnly || messageStore.selectedId === null)) uiStore.readingOpen = false;
  });

  onMount(() => {
    const off = api.onOpen(request => {
      openFromNotification(request).catch(e => console.error('Failed to open the message:', e));
    });
    return () => { off.then(unlisten => unlisten()); };
  });

  // Load every account's saved drafts (All Inboxes shows several accounts).
  const loadedDrafts = new Set<string>();
  $effect(() => {
    for (const a of accountStore.mailAccounts) {
      if (loadedDrafts.has(a.id)) continue;
      loadedDrafts.add(a.id);
      draftStore.loadForAccount(a.id);
    }
  });

  /**
   * Where the page gets file drops itself (Windows: Tauri's drop handler is
   * off there), a file dropped outside a drop zone mustn't open in the
   * window: no drop there.  (On Linux Tauri takes file drops: fileDrop.svelte.ts.)
   */
  function blockFileDrop(e: DragEvent) {
    if (e.defaultPrevented || ![...(e.dataTransfer?.types ?? [])].includes('Files')) return;
    e.preventDefault();
    if (e.type === 'dragover' && e.dataTransfer) e.dataTransfer.dropEffect = 'none';
  }
</script>

<!-- Ctrl+1 / Ctrl+2: Mail / Calendar -->
<svelte:window onkeydown={modeShortcut} ondragover={blockFileDrop} ondrop={blockFileDrop} />

<div
  class="app-shell"
  class:with-rail={settingsStore.general.modeSwitcher === 'rail'}
  class:list-only={uiStore.listOnly}
  class:over-list={overList}
  style:--sidebar-w="{uiStore.sidebarCollapsed ? 0 : uiStore.sidebarWidth}px"
  style:--sidebar-open-w="{uiStore.sidebarWidth}px"
  style:--list-w="{uiStore.listCollapsed ? 0 : uiStore.listWidth}px"
>
  {#if settingsStore.general.modeSwitcher === 'rail'}
    <AppRail />
  {/if}

  <aside class="pane pane-sidebar" class:closed={uiStore.sidebarCollapsed} inert={uiStore.mode !== 'mail' || uiStore.sidebarCollapsed}>
    <AccountSidebar />
  </aside>

  <PaneResizer onDrag={(d) => uiStore.resizeSidebar(d)} onReset={() => uiStore.resetSidebar()} />

  <section class="pane pane-list" class:collapsed={uiStore.listCollapsed && !uiStore.listOnly} inert={uiStore.mode !== 'mail' || overList}>
    <MessageList />
  </section>

  {#if !uiStore.listOnly}
    <PaneResizer onDrag={(d) => uiStore.resizeList(d)} onReset={() => uiStore.resetList()} />
  {/if}

  <main class="pane pane-viewer" inert={uiStore.mode !== 'mail' || (uiStore.listOnly && !overList)}>
    <MessageViewer />
  </main>

  <!-- Over the mail panes, which stay as they were (scroll, drafts) underneath. -->
  {#if uiStore.mode === 'calendar'}
    <CalendarPage />
  {/if}

  {#if uiStore.settingsOpen}
    <SettingsPage />
  {/if}

</div>

<ContextMenu />
{#if tagPopover.target}
  {@const t = tagPopover.target}
  {#key t}
    <TagPopover targets={t.targets} at={{ x: t.x, y: t.y }} onclose={() => tagPopover.close()} />
  {/key}
{/if}
<LinkWarning />
<FolderDialog />
<ColorPickerHost />
{#if eventEditor.answer}
  <AnswerDialog />
{/if}
{#if importStore.state}
  <ImportDialog />
{/if}
<ReminderStack />
<OutboxToasts />
<AddAccountModal open={uiStore.addingAccount} onclose={() => uiStore.closeAddAccount()} onadded={onAccountAdded} />

<style>

</style>

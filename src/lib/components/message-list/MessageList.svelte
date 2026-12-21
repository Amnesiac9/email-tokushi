<script lang="ts">
  import MessageListItem from './MessageListItem.svelte';
  import ThreadMessages from './ThreadMessages.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import MessageListSkeleton from './MessageListSkeleton.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { draftStore } from '$lib/stores/draft.svelte';
  import { syncStore } from '$lib/stores/sync.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
  import { undoStore } from '$lib/stores/undo.svelte';
  import { markReadStore } from '$lib/stores/markRead.svelte';
  import { clock } from '$lib/stores/clock.svelte';
  import { groupMessages, type MessageGroup } from '$lib/messageList';
  import type { ListFilter } from '$lib/stores/messages.svelte';
  import { api, type MessageSort, type MessageSummary } from '$lib/api';
  import { tick, untrack } from 'svelte';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { messageMenu } from '$lib/menus';
  import Icon from '../ui/Icon.svelte';
  import SearchBox from './SearchBox.svelte';
  import SearchResultsBar from '../search/SearchResultsBar.svelte';
  import SearchPeople from '../search/SearchPeople.svelte';
  import SearchEvents from '../search/SearchEvents.svelte';
  import { searchStore } from '$lib/stores/search.svelte';
  import { outboxStore } from '$lib/stores/outbox.svelte';
  import { backToList, openAdjacent } from '$lib/readingView';
  import { emailFind, inEmailPane } from '$lib/stores/emailFind.svelte';
  import DraftTabs from '../compose/DraftTabs.svelte';
  import SelectionActions from '../viewer/SelectionActions.svelte';

  function onRowClick(id: number, e: MouseEvent | KeyboardEvent) {
    if (e.shiftKey) {
      messageStore.selectRange(id, displayOrder);
    } else if (e.ctrlKey || e.metaKey) {
      messageStore.toggleSelect(id);
    } else {
      selectMessage(id);
    }
  }

  function selectMessage(id: number) {
    const opened = messageStore.find(id);
    if (!opened) return;
    const aid = opened.account_id;

    // A new email being written moves to the draft bar so the message shows.
    if (draftStore.composeOpen && draftStore.activeDraft?.replyToId === null) {
      draftStore.backgroundActive();
    }

    // ── Drafts folder: open composer instead of raw email viewer ──────────────
    if (folderStore.isDraftsFolder) {
      const msg = messageStore.messages.find(m => m.id === id);
      if (msg) {
        const matchingDraft = draftStore.drafts.find(
          d => d.accountId === aid && d.subject === msg.subject
        );
        if (matchingDraft) {
          if (matchingDraft.replyToId !== null && matchingDraft.folderId) {
            accountStore.activeAccountId = aid;
            folderStore.setActive(matchingDraft.folderId);
            messageStore.load(aid, matchingDraft.folderId);
            messageStore.select(matchingDraft.replyToId);
          }
          draftStore.restoreDraft(matchingDraft.id);
          return;
        }
      }
    }

    // A result was useful: keep the search among the recent ones.
    if (messageStore.searching) searchStore.remember(messageStore.searchText);
    uiStore.openReading();
    messageStore.select(id);
  }

  // ── Groups: pinned first, then by date (or sender) ───────────────────────
  /** The account shown ('' for All Inboxes). */
  const aid    = $derived(folderStore.unified ? '' : (accountStore.activeAccountId ?? ''));
  /** The folder shown (not All Inboxes), for its server message count. */
  const openFolder = $derived(aid ? folderStore.getFolders(aid).find(f => f.id === folderStore.activeFolder) : undefined);
  const folder = $derived(folderStore.activeFolder ?? '');
  /** Pinned stays collapsed per account (and for All Inboxes) across restarts. */
  const pinnedKey = $derived(`pinned:${aid || 'unified'}`);

  // One row per conversation (its newest message), unless that's turned off.
  const groups = $derived.by((): MessageGroup[] => {
    const rows   = messageStore.rows;
    const pinned = rows.filter(r => r.pinned).map(r => r.head);
    const rest   = rows.filter(r => !r.pinned).map(r => r.head);
    const grouped = groupMessages(rest, messageStore.sort, clock.today);
    return pinned.length ? [{ key: pinnedKey, label: 'Pinned', messages: pinned }, ...grouped] : grouped;
  });

  /** Rows in a group with something unread (counted as the rows' own dots are). */
  function unreadIn(group: MessageGroup): number {
    return group.messages.filter(m => (messageStore.rowOf(m.id)?.members ?? [m]).some(x => !x.is_read)).length;
  }

  function toggleGroup(key: string) {
    uiStore.toggleGroup(key);
  }

  /** Rows in display order, skipping collapsed groups (for Shift-click / Ctrl+A). */
  const displayOrder = $derived(
    groups.filter(g => !uiStore.collapsedGroups.has(g.key)).flatMap(g => g.messages.map(m => m.id))
  );

  // For previous / next over the list (reading pane: Fill).
  $effect(() => {
    uiStore.listOrder = displayOrder;
  });

  /** Download progress while this folder's mail is still arriving. */
  const progress = $derived(aid ? syncStore.progressFor(aid, folder) : null);

  // ── Sync now (the open folder, or every Inbox in All Inboxes) ───────────
  /** The folders the list shows. */
  const shownFolders = $derived(
    folderStore.unified
      ? folderStore.unifiedSources
      : aid && folder ? [{ account_id: aid, folder_id: folder }] : [],
  );
  let syncPressed = $state(false);
  const syncingHere = $derived(
    syncPressed || shownFolders.some(f => {
      const s = syncStore.statuses[f.account_id];
      return s?.state === 'syncing' && s.folder_id === f.folder_id;
    }),
  );

  function syncShown() {
    for (const f of shownFolders) {
      api.syncNow(f.account_id, f.folder_id).catch(e => console.error('Sync failed:', e));
    }
    // Spin at least a moment, so the click is seen even when nothing's new.
    syncPressed = true;
    setTimeout(() => (syncPressed = false), 900);
  }

  // ── Sort / filter popovers ───────────────────────────────────────────────
  const sortOptions: { value: MessageSort; label: string }[] = [
    { value: 'newest',  label: 'Newest first' },
    { value: 'oldest',  label: 'Oldest first' },
    { value: 'sender',  label: 'From' },
    { value: 'subject', label: 'Subject' },
  ];

  const filterOptions: { key: keyof ListFilter; label: string }[] = [
    { key: 'unreadOnly',  label: 'Unread' },
    { key: 'flaggedOnly', label: 'Flagged' },
  ];

  let openMenu = $state<'sort' | 'filter' | null>(null);

  function toggleMenu(menu: 'sort' | 'filter') {
    openMenu = openMenu === menu ? null : menu;
  }

  function onWindowPointerDown(e: PointerEvent) {
    if (openMenu && !(e.target as Element | null)?.closest('.list-tool')) openMenu = null;
  }

  // ── Search ───────────────────────────────────────────────────────────────
  let searchOpen  = $state(false);
  /** The header is wide enough (reading pane Fill, or a wide list) for the search field itself. */
  let headerWidth = $state(0);
  const inlineSearch = $derived(headerWidth >= 640);
  let searchInput = $state<HTMLInputElement | null>(null);
  let searchTimer: ReturnType<typeof setTimeout> | null = null;
  const showSearch = $derived(searchOpen || messageStore.searchText !== '');

  async function openSearch() {
    searchOpen = true;
    await tick();
    searchInput?.focus();
    searchInput?.select();
  }

  function onSearchInput(text: string) {
    messageStore.searchText = text;
    if (searchTimer) clearTimeout(searchTimer);
    searchTimer = setTimeout(() => runSearch(text), 300);
  }

  /** Search now (Enter, a suggestion, a person or sender picked). */
  function runSearch(text: string) {
    if (searchTimer) clearTimeout(searchTimer);
    searchOpen = true;
    messageStore.searchText = text;
    searchStore.reset();
    messageStore.search(text);
    searchStore.loadTab();
  }

  function closeSearch() {
    if (searchTimer) clearTimeout(searchTimer);
    searchOpen = false;
    searchStore.reset();
    messageStore.search('');
    searchInput?.blur();
  }

  // Elsewhere asks for a search (e.g. the reading pane's "Emails from …").
  $effect(() => {
    const request = searchStore.request;
    if (!request) return;
    untrack(() => {
      searchStore.request = null;
      backToList();
      runSearch(request);
    });
  });

  // Opening a folder ends a search.
  $effect(() => {
    void folder;
    void aid;
    untrack(() => { if (!messageStore.searchText) searchOpen = false; });
  });

  /**
   * Tag before the preview: the account in All Inboxes, the folder in search
   * results (they span folders), or both.
   */
  function folderLabel(m: MessageSummary): string | undefined {
    const parts: string[] = [];
    if (folderStore.unified) parts.push(accountStore.label(m.account_id));
    if (messageStore.searching) {
      const f = folderStore.getFolders(m.account_id).find(f => f.id === m.folder_id);
      if (f) parts.push(f.name.split(f.delimiter ?? '/').pop() ?? f.name);
    }
    return parts.length ? parts.join(' · ') : undefined;
  }

  const emptyText = $derived(
    messageStore.searching
      ? messageStore.searchTab === 'attachments'
        ? `No attachments match “${messageStore.searchText.trim()}”`
        : `No messages match “${messageStore.searchText.trim()}”`
      : messageStore.filter.unreadOnly && messageStore.filter.flaggedOnly ? 'No unread flagged messages'
      : messageStore.filter.unreadOnly ? 'No unread messages'
      : messageStore.filter.flaggedOnly ? 'No flagged messages'
      : 'No messages'
  );

  // ── Infinite scroll ──────────────────────────────────────────────────────
  let scrollEl = $state<HTMLDivElement | null>(null);

  /** The last group is open, so scrolling to the end should load older mail. */
  const tailOpen = $derived(!groups.length || !uiStore.collapsedGroups.has(groups[groups.length - 1].key));

  function maybeLoadMore() {
    if (!scrollEl || !tailOpen) return;
    const { scrollTop, scrollHeight, clientHeight } = scrollEl;
    if (scrollHeight - scrollTop - clientHeight < 200) messageStore.loadMore();
  }

  // Another folder opens at its top.  Set explicitly: with the UI size
  // above 100%, WebKitGTK can leave a list scrolled past shorter content.
  $effect(() => {
    void aid;
    void folder;
    if (scrollEl) scrollEl.scrollTop = 0;
  });

  // Collapsing groups (or a short filtered list) can leave nothing to scroll.
  $effect(() => {
    void groups;
    void uiStore.collapsedGroups.size;
    void messageStore.loadingMore;
    tick().then(maybeLoadMore);
  });

  // List shortcuts (not while typing, where Ctrl+Z belongs to the editor):
  // Delete removes the selection, Ctrl+A selects every loaded row, Ctrl+Z
  // undoes the last delete / read change, Escape drops back to the open
  // message.  With a message open over the list (reading pane: Fill), Escape
  // goes back to the list and Ctrl+, / Ctrl+. open the previous / next one.
  function onKeydown(e: KeyboardEvent) {
    if (uiStore.mode !== 'mail') return;
    if (e.key === 'Escape' && openMenu) { openMenu = null; return; }
    if (e.key.toLowerCase() === 'f' && (e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && !uiStore.settingsOpen) {
      e.preventDefault();
      // In the open email: find in it.  Elsewhere: search the mail.
      if (inEmailPane()) emailFind.show();
      else openSearch();
      return;
    }
    const t = e.target as HTMLElement | null;
    if (t && (t.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName))) return;
    if (uiStore.settingsOpen) return;

    const reading = uiStore.listOnly && uiStore.readingOpen;
    const plainCtrl = (e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey;
    if (reading && plainCtrl && (e.key === ',' || e.key === '.')) {
      e.preventDefault();
      openAdjacent(e.key === ',' ? -1 : 1);
      return;
    }
    // (Not while a dialog or popover is open: Escape closes that.)
    if (reading && e.key === 'Escape' && !e.defaultPrevented && !messageStore.multiSelected
        && !document.querySelector('[role="dialog"], [role="menu"]')) {
      backToList();
      return;
    }

    if (e.key === 'Delete' && (messageStore.selection.size > 0 || messageStore.selectedId !== null)) {
      e.preventDefault();
      messageStore.removeSelected();
    } else if (e.key.toLowerCase() === 'z' && (e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey) {
      e.preventDefault();
      undoStore.undo();
    } else if (e.key.toLowerCase() === 'a' && plainCtrl && !reading) {
      e.preventDefault();
      messageStore.selectAll(displayOrder);
    } else if (e.key === 'Escape' && messageStore.multiSelected) {
      messageStore.collapseSelection();
    } else if (e.key === 'Escape' && messageStore.searching) {
      closeSearch();
    }
  }
</script>

<svelte:window onkeydown={onKeydown} onpointerdown={onWindowPointerDown} />

<div class="message-list-header" bind:clientWidth={headerWidth}>
  <!-- As in the calendar's header: hide / show the sidebar. -->
  <button
    type="button"
    class="panel-btn"
    title={uiStore.sidebarCollapsed ? 'Show sidebar' : 'Hide sidebar'}
    aria-label={uiStore.sidebarCollapsed ? 'Show sidebar' : 'Hide sidebar'}
    onclick={() => uiStore.toggleSidebar()}
  >
    <Icon name="panelLeft" size={15} />
  </button>
  {#if messageStore.searching}
    <!-- The list is filtered: say so, with a quick way back. -->
    <span class="list-title search-title"><Icon name="search" size={13} /> Search results</span>
    <button type="button" class="clear-search" title="Clear the search and show {folderStore.activeFolderName} (Esc)" onclick={closeSearch}>
      <Icon name="close" size={10} strokeWidth={2.5} /> Clear
    </button>
  {:else}
    <span class="list-title">{folderStore.activeFolderName}</span>
  {/if}
  {#if !messageStore.searching && shownFolders.length > 0}
    <button
      type="button"
      class="tool-btn sync-btn"
      class:syncing={syncingHere}
      title="Sync now"
      aria-label="Sync now"
      onclick={syncShown}
    >
      <Icon name="refresh" size={13} />
    </button>
  {/if}
  {#if progress}
    <span class="sync-progress" title="Downloading mail">
      <svg class="spin" width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round">
        <path d="M21 12a9 9 0 1 1-9-9"/>
      </svg>
      {progress.done.toLocaleString()}{progress.total !== null ? ` / ${progress.total.toLocaleString()}` : ''}
    </span>
  {/if}

  {#if inlineSearch}
    <SearchBox
      inline
      bind:inputEl={searchInput}
      value={messageStore.searchText}
      placeholder="Search mail, people, events (Ctrl+F)"
      busy={messageStore.serverSearching}
      oninput={onSearchInput}
      onsearch={runSearch}
      onclose={closeSearch}
    />
  {/if}

  <div class="list-tools" class:after-search={inlineSearch}>
    {#if !inlineSearch}
      <button
        type="button"
        class="tool-btn"
        class:active={messageStore.searching}
        aria-expanded={showSearch}
        title="Search (Ctrl+F)"
        onclick={() => (showSearch ? closeSearch() : openSearch())}
      >
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/>
        </svg>
      </button>
    {/if}
    <div class="list-tool">
      <button
        type="button"
        class="tool-btn"
        class:active={messageStore.sort !== 'newest'}
        aria-haspopup="menu"
        aria-expanded={openMenu === 'sort'}
        title="Sort: {sortOptions.find(o => o.value === messageStore.sort)?.label}"
        onclick={() => toggleMenu('sort')}
      >
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <path d="m3 16 4 4 4-4"/><path d="M7 20V4"/>
          <path d="m21 8-4-4-4 4"/><path d="M17 4v16"/>
        </svg>
      </button>
      {#if openMenu === 'sort'}
        <div class="tool-menu" role="menu" aria-label="Sort by">
          <div class="tool-menu-title">Sort by</div>
          {#each sortOptions as opt (opt.value)}
            <button
              type="button"
              class="tool-menu-item"
              role="menuitemradio"
              aria-checked={messageStore.sort === opt.value}
              onclick={() => { messageStore.setSort(opt.value); openMenu = null; }}
            >
              <span class="tool-check">{#if messageStore.sort === opt.value}✓{/if}</span>
              {opt.label}
            </button>
          {/each}
        </div>
      {/if}
    </div>

    <div class="list-tool">
      <button
        type="button"
        class="tool-btn"
        class:active={messageStore.filterActive}
        aria-haspopup="menu"
        aria-expanded={openMenu === 'filter'}
        title="Filter"
        onclick={() => toggleMenu('filter')}
      >
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <path d="M3 5h18l-7 8.5V19l-4 2v-7.5z"/>
        </svg>
        {#if messageStore.filterActive}<span class="tool-dot"></span>{/if}
      </button>
      {#if openMenu === 'filter'}
        <div class="tool-menu" role="menu" aria-label="Filter">
          <div class="tool-menu-title">Show only</div>
          {#each filterOptions as opt (opt.key)}
            <button
              type="button"
              class="tool-menu-item"
              role="menuitemcheckbox"
              aria-checked={messageStore.filter[opt.key]}
              onclick={() => messageStore.setFilter({ [opt.key]: !messageStore.filter[opt.key] })}
            >
              <span class="tool-check">{#if messageStore.filter[opt.key]}✓{/if}</span>
              {opt.label}
            </button>
          {/each}
          <div class="tool-menu-sep"></div>
          <button
            type="button"
            class="tool-menu-item"
            role="menuitem"
            disabled={!messageStore.filterActive}
            onclick={() => { messageStore.setFilter({ unreadOnly: false, flaggedOnly: false }); openMenu = null; }}
          >
            <span class="tool-check"></span>
            Clear filters
          </button>
        </div>
      {/if}
    </div>
  </div>
</div>

{#if showSearch && !inlineSearch}
  <SearchBox
    bind:inputEl={searchInput}
    value={messageStore.searchText}
    placeholder="Search mail, people, events (try from:, subject:)"
    busy={messageStore.serverSearching}
    oninput={onSearchInput}
    onsearch={runSearch}
    onclose={closeSearch}
  />
{/if}
{#if messageStore.searching}
  <SearchResultsBar />
{/if}

<!-- Reading pane set to Fill: the selected rows' actions (else they're in the reading pane). -->
{#if uiStore.listOnly && messageStore.multiSelected}
  <div class="bulk-bar">
    <span class="bulk-count">{messageStore.selection.size} selected</span>
    <SelectionActions />
    <button type="button" class="bulk-clear" onclick={() => messageStore.collapseSelection()}>Clear selection (Esc)</button>
  </div>
{/if}

{#if messageStore.actionError}
  <div class="action-error" role="alert">
    <span>{messageStore.actionError}</span>
    <button type="button" aria-label="Dismiss" onclick={() => (messageStore.actionError = null)}>×</button>
  </div>
{/if}
{#if undoStore.error}
  <div class="action-error" role="alert">
    <span>{undoStore.error}</span>
    <button type="button" aria-label="Dismiss" onclick={() => (undoStore.error = null)}>×</button>
  </div>
{/if}
<!-- Mark all as read still going on the server (long on Outlook). -->
{#each markReadStore.shown as job (`${job.accountId}/${job.folderId}`)}
  <div
    class="task-bar"
    role="status"
    title={accountStore.nameOf(job.accountId)}
  >
    <div class="task-row">
      <span class="task-text">
        {job.stopping ? 'Stopping' : 'Marking'} {markReadStore.folderName(job.accountId, job.folderId)} as read
        {#if job.total > 0}
          <span class="task-count">{job.done.toLocaleString()} of {job.total.toLocaleString()}</span>
        {:else}
          <span class="task-count">counting…</span>
        {/if}
      </span>
      <button type="button" class="task-stop" disabled={job.stopping} onclick={() => markReadStore.stop(job)}>Stop</button>
    </div>
    <div class="task-track"><div class="task-fill" style:width="{job.total ? (100 * job.done) / job.total : 0}%"></div></div>
  </div>
{/each}

<!-- Mail from beyond the sync window, downloaded on request. -->
{#snippet serverOlder()}
  <div class="server-older">
    {#if messageStore.olderError}
      <span class="server-older-error">{messageStore.olderError}</span>
    {/if}
    <button
      type="button"
      class="load-older"
      disabled={messageStore.loadingOlder}
      onclick={() => messageStore.loadOlder()}
      title="Mail older than the sync window isn't kept on this computer"
    >
      {#if messageStore.loadingOlder}Loading from the server…{:else}Load older messages from the server{/if}
    </button>
    {#if openFolder?.total_count != null}
      <span class="server-older-count">{openFolder.total_count.toLocaleString()} on the server</span>
    {/if}
  </div>
{/snippet}

<div class="list-scroll" bind:this={scrollEl} onscroll={maybeLoadMore}>
  {#if messageStore.searching && messageStore.searchTab === 'people'}
    <SearchPeople onsearch={runSearch} />
  {:else if messageStore.searching && messageStore.searchTab === 'events'}
    <SearchEvents />
  {:else if messageStore.loading && messageStore.messages.length === 0}
    <MessageListSkeleton />
  {:else if messageStore.messages.length === 0 && progress && !messageStore.filterActive}
    <MessageListSkeleton />
  {:else if messageStore.messages.length === 0 && !(messageStore.searching && messageStore.related.length)}
    <div class="list-empty">
      <svg width="32" height="32" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" style="opacity:0.3">
        <rect x="2" y="4" width="20" height="16" rx="2"/>
        <path d="m22 7-8.97 5.7a1.94 1.94 0 0 1-2.06 0L2 7"/>
      </svg>
      <span>{emptyText}</span>
      {#if (openFolder?.total_count ?? 0) > 0 && messageStore.canLoadOlder(openFolder?.total_count)}
        {@render serverOlder()}
      {/if}
      {#if messageStore.filterActive}
        <button type="button" class="list-empty-clear" onclick={() => messageStore.setFilter({ unreadOnly: false, flaggedOnly: false })}>
          Clear filters
        </button>
      {/if}
    </div>
  {:else}
    {#each groups as group, gi (group.key)}
      {@const collapsed = uiStore.collapsedGroups.has(group.key)}
      {@const unread = unreadIn(group)}
      <section class="msg-group">
        {#if group.label}
          <button
            type="button"
            class="msg-group-header"
            aria-expanded={!collapsed}
            onclick={() => toggleGroup(group.key)}
          >
            <svg class="msg-group-chevron" class:collapsed width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
              <path d="m6 9 6 6 6-6"/>
            </svg>
            {#if group.key === pinnedKey}
              <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
                <line x1="12" y1="17" x2="12" y2="22"/>
                <path d="M5 17h14v-1.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V6h1a2 2 0 0 0 0-4H8a2 2 0 0 0 0 4h1v4.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24Z"/>
              </svg>
            {/if}
            <span class="msg-group-label">{group.label}</span>
            {#if unread}
              <span class="msg-group-unread" title="{unread} unread">
                <span class="msg-group-unread-dot"></span>{unread}
              </span>
            {/if}
            {#if collapsed}
              <span class="msg-group-count">
                {group.messages.length}{gi === groups.length - 1 && messageStore.hasMore ? '+' : ''}
              </span>
            {/if}
          </button>
        {/if}
        {#if !collapsed}
          {#each group.messages as message (message.id)}
            {@const members = messageStore.rowOf(message.id)?.members ?? [message]}
            {@const threadCount = message.conversation_id && settingsStore.general.conversationView && !messageStore.searching
              ? Math.max(message.thread_count, members.length) : 1}
            {@const conversation = settingsStore.general.conversationView && !messageStore.searching && !!message.conversation_id}
            {@const hasDraft = draftStore.draftsIn(messageStore.threadOf(message) ?? members).length > 0
              || (conversation && messageStore.draftsOf(message).length > 0)}
            <!-- A conversation with a draft opens too, to show the draft. -->
            {@const expandable = threadCount > 1 || (conversation && hasDraft)}
            {@const expanded = expandable && messageStore.isExpanded(message)}
            <MessageListItem
              {message}
              accountId={message.account_id}
              selected={messageStore.isSelected(message.id)}
              unread={members.some(m => !m.is_read)}
              {threadCount}
              {expandable}
              {expanded}
              gutter={settingsStore.general.conversationView && !messageStore.searching}
              ontoggle={() => messageStore.toggleExpanded(message)}
              folderLabel={folderLabel(message)}
              {hasDraft}
              highlight={messageStore.searching ? messageStore.highlight : []}
              hit={messageStore.searching ? messageStore.searchHits[message.id] : undefined}
              onclick={(e) => onRowClick(message.id, e)}
              oncontextmenu={(e) => contextMenu.open(e, messageMenu(message, selectMessage))}
            />
            {#if expanded}
              <ThreadMessages head={message} {members} onopen={selectMessage} />
            {/if}
          {/each}
        {/if}
      </section>
    {/each}

    <!-- Close matches, after the results and clearly apart from them. -->
    {#if messageStore.searching && messageStore.related.length}
      <section class="msg-group related">
        <div class="related-header">
          <span class="related-title">Close matches</span>
          <span class="related-desc">Not exactly what you searched for, but related: to or mentioning them, or the words anywhere</span>
        </div>
        {#each messageStore.related as message (message.id)}
          <MessageListItem
            {message}
            accountId={message.account_id}
            selected={messageStore.isSelected(message.id)}
            folderLabel={folderLabel(message)}
            highlight={messageStore.highlight}
            hit={messageStore.searchHits[message.id]}
            onclick={(e) => { if (!(e.shiftKey || e.ctrlKey || e.metaKey)) selectMessage(message.id); }}
            oncontextmenu={(e) => contextMenu.open(e, messageMenu(message, selectMessage))}
          />
        {/each}
      </section>
    {/if}

    {#if !tailOpen && messageStore.hasMore && !messageStore.loadingMore}
      <button type="button" class="load-older" onclick={() => messageStore.loadMore()}>Load older messages</button>
    {/if}
    {#if messageStore.canLoadOlder(openFolder?.total_count)}
      {@render serverOlder()}
    {/if}
  {/if}

  {#if messageStore.loadingMore}
    <div class="load-more-spinner">
      <svg class="spin" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round">
        <path d="M21 12a9 9 0 1 1-9-9"/>
      </svg>
    </div>
  {/if}
</div>

{#if uiStore.listOnly && (draftStore.trayDrafts.length > 0 || outboxStore.scheduled.length > 0)}
  <DraftTabs />
{/if}

{#if undoStore.toast}
  <div class="undo-toast" role="status">
    <span>{undoStore.toast.label}</span>
    <button type="button" class="undo-btn" onclick={() => undoStore.undo()} disabled={undoStore.busy}>
      Undo <kbd>Ctrl+Z</kbd>
    </button>
    <button type="button" class="undo-close" aria-label="Dismiss" onclick={() => undoStore.dismiss()}>×</button>
  </div>
{/if}

<style>
  .bulk-bar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px 10px;
    padding: 7px 12px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--accent-dim);
    flex-shrink: 0;
  }

  .bulk-count {
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
    color: var(--text-primary);
  }

  .bulk-clear {
    margin-left: auto;
    border: none;
    background: none;
    color: var(--text-tertiary);
    font: inherit;
    font-size: var(--text-xs);
    cursor: pointer;
  }

  .bulk-clear:hover {
    color: var(--text-primary);
    text-decoration: underline;
  }

  .undo-toast {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 6px 8px 8px;
    padding: 7px 8px 7px 12px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-overlay);
    box-shadow: var(--shadow-md);
    font-size: var(--text-xs);
    color: var(--text-primary);
    flex-shrink: 0;
  }

  .undo-toast span { flex: 1; }

  .undo-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    border: none;
    border-radius: 4px;
    padding: 3px 8px;
    background: var(--accent-dim);
    color: var(--accent);
    font: inherit;
    font-weight: var(--weight-semibold);
    cursor: pointer;
  }

  .undo-btn:hover:not(:disabled) { background: var(--accent); color: var(--on-accent); }

  .undo-btn kbd {
    font-family: inherit;
    font-weight: var(--weight-normal);
    opacity: 0.7;
  }

  .undo-close {
    border: none;
    background: none;
    color: var(--text-tertiary);
    font-size: 14px;
    line-height: 1;
    cursor: pointer;
  }

  .undo-close:hover { color: var(--text-primary); }

  .search-title {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--accent);
  }

  .clear-search {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
    padding: 2px 8px 2px 6px;
    border: 1px solid var(--accent-border);
    border-radius: 10px;
    background: var(--accent-dim);
    color: var(--accent);
    font: inherit;
    font-size: var(--text-xs);
    font-weight: var(--weight-medium);
    cursor: pointer;
  }

  .clear-search:hover {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent);
  }

  /* ── Close matches (search) ── */
  .related-header {
    display: flex;
    flex-direction: column;
    gap: 1px;
    padding: 10px 12px 7px;
    border-top: 3px double var(--border-muted);
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-overlay);
  }

  .related-title {
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    letter-spacing: var(--tracking-wide);
    text-transform: uppercase;
    color: var(--text-secondary);
  }

  .related-desc {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .list-title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }

  /* Where the calendar header has it (12px in, 30px square). */
  .panel-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    width: 30px;
    height: 30px;
    margin-left: -2px;
    padding: 0;
    border: none;
    border-radius: 6px;
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .panel-btn:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .sync-btn {
    flex-shrink: 0;
    margin-left: -4px;
  }

  .sync-btn.syncing :global(svg) {
    animation: spin 0.9s linear infinite;
  }

  .list-tools {
    display: flex;
    align-items: center;
    gap: 2px;
    margin-left: auto;
  }
  /* The search field before them takes the free space. */
  .list-tools.after-search { margin-left: 0; }

  .list-tool {
    position: relative;
  }

  .tool-btn {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 26px;
    height: 24px;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--text-tertiary);
    cursor: pointer;
    transition: background 0.1s, color 0.1s;
  }

  .tool-btn:hover,
  .tool-btn[aria-expanded='true'] {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .tool-btn.active {
    color: var(--accent);
  }

  .tool-dot {
    position: absolute;
    top: 3px;
    right: 4px;
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: var(--accent);
  }

  .tool-menu {
    position: absolute;
    top: calc(100% + 4px);
    right: 0;
    z-index: 20;
    min-width: 170px;
    padding: 4px;
    background: var(--bg-overlay);
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    box-shadow: var(--shadow-md);
    font-weight: var(--weight-normal);
  }

  .tool-menu-title {
    padding: 4px 8px 4px;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .tool-menu-item {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 5px 8px;
    border: none;
    border-radius: 4px;
    background: none;
    color: var(--text-primary);
    font: inherit;
    font-size: var(--text-sm);
    text-align: left;
    cursor: pointer;
  }

  .tool-menu-item:hover:not(:disabled) {
    background: var(--accent-dim);
  }

  .tool-menu-item:disabled {
    color: var(--text-disabled);
    cursor: default;
  }

  .tool-check {
    width: 12px;
    color: var(--accent);
    font-size: var(--text-xs);
  }

  .tool-menu-sep {
    height: 1px;
    margin: 4px 2px;
    background: var(--border-subtle);
  }

  .list-scroll {
    overflow-y: auto;
    flex: 1;
  }

  .list-empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    padding: 56px 16px 24px;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
  }

  .list-empty-clear,
  .load-older {
    border: 1px solid var(--border-muted);
    border-radius: 4px;
    background: none;
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--text-xs);
    padding: 4px 10px;
    cursor: pointer;
  }

  .list-empty-clear:hover,
  .load-older:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .load-older {
    display: block;
    margin: 12px auto;
  }

  .load-older:disabled { cursor: progress; opacity: 0.7; }

  .server-older {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    padding-bottom: 12px;
  }

  .server-older .load-older { margin: 12px auto 2px; }

  .server-older-count {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .server-older-error {
    margin-top: 10px;
    max-width: 90%;
    text-align: center;
    font-size: var(--text-xs);
    color: var(--color-error);
  }

  /* ── Group headers (sticky within their group while scrolling) ── */
  .msg-group-header {
    position: sticky;
    top: 0;
    z-index: 2;
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 6px 12px 5px 10px;
    border: none;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-elevated);
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    letter-spacing: var(--tracking-wide);
    text-transform: uppercase;
    text-align: left;
    cursor: pointer;
  }

  .msg-group-header:hover {
    color: var(--text-primary);
  }

  .msg-group + .msg-group .msg-group-header {
    border-top: 1px solid var(--border-subtle);
  }

  .msg-group-chevron {
    flex-shrink: 0;
    transition: transform 120ms;
  }

  .msg-group-chevron.collapsed {
    transform: rotate(-90deg);
  }

  /* Unread rows in the group, shown open or collapsed (a collapsed Pinned
     group would otherwise hide new mail). */
  .msg-group-unread {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    margin-left: 2px;
    color: var(--color-unread);
    letter-spacing: normal;
    font-variant-numeric: tabular-nums;
  }

  .msg-group-unread-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--color-unread);
  }

  .msg-group-count {
    margin-left: auto;
    font-weight: var(--weight-normal);
    color: var(--text-tertiary);
    font-variant-numeric: tabular-nums;
  }

  .sync-progress {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: var(--text-xs);
    font-weight: 400;
    color: var(--text-tertiary);
    font-variant-numeric: tabular-nums;
  }

  .action-error {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 6px 8px 0;
    padding: 6px 10px;
    border-radius: 6px;
    font-size: var(--text-xs);
    color: var(--text-primary);
    background: color-mix(in srgb, var(--color-error, #d4614e) 18%, transparent);
  }

  .action-error span { flex: 1; }

  .task-bar {
    margin: 6px 8px 0;
    padding: 6px 10px 7px;
    border-radius: 6px;
    background: var(--bg-overlay);
    font-size: var(--text-xs);
    color: var(--text-secondary);
  }

  .task-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .task-text {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .task-count {
    margin-left: 4px;
    color: var(--text-tertiary);
    font-variant-numeric: tabular-nums;
  }

  .task-stop {
    border: none;
    background: none;
    padding: 0;
    color: var(--accent);
    font: inherit;
    cursor: pointer;
  }
  .task-stop:disabled { color: var(--text-tertiary); cursor: default; }

  .task-track {
    height: 3px;
    margin-top: 5px;
    border-radius: 2px;
    background: var(--border-subtle);
    overflow: hidden;
  }

  .task-fill {
    height: 100%;
    background: var(--accent);
    transition: width 200ms;
  }

  .action-error button {
    background: none;
    border: none;
    color: var(--text-secondary);
    cursor: pointer;
    font-size: 14px;
    line-height: 1;
  }

  .load-more-spinner {
    display: flex;
    justify-content: center;
    padding: 12px;
    color: var(--text-tertiary);
  }

  .spin {
    animation: spin 0.8s linear infinite;
  }

  @keyframes spin {
    from { transform: rotate(0deg); }
    to   { transform: rotate(360deg); }
  }
</style>

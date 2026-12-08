<script lang="ts">
  // Mini month and every account's calendars (show / hide, colour).
  import MiniMonth from './MiniMonth.svelte';
  import ModeSwitcher from '../layout/ModeSwitcher.svelte';
  import Icon from '../ui/Icon.svelte';
  import AccountIcon from '../ui/AccountIcon.svelte';
  import { api, errorMessage, type Account, type Calendar } from '$lib/api';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { calendarStore, CALENDAR_COLORS } from '$lib/stores/calendar.svelte';
  import { contextMenu, type MenuItem } from '$lib/stores/contextMenu.svelte';
  import { sameDay } from '$lib/calendar/dates';
  import { eventEditor } from '$lib/stores/eventEditor.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
  import { importStore } from '$lib/stores/importEvents.svelte';
  import SidebarFooter from '../layout/SidebarFooter.svelte';

  const byAccount = $derived(
    accountStore.calendarAccounts.map(account => ({
      account,
      calendars: calendarStore.calendars.filter(c => c.account_id === account.id),
      status: calendarStore.statuses[account.id],
    })),
  );

  let signingIn = $state<string | null>(null);
  let signInError = $state<string | null>(null);

  async function signIn(account: Account) {
    signingIn = account.id;
    signInError = null;
    try {
      await api.reauthorizeMicrosoft(account.id);
    } catch (e) {
      signInError = errorMessage(e);
    } finally {
      signingIn = null;
    }
  }

  /** Someone else's calendar: "Mina Okada" (shown under the name). */
  function sharedBy(c: Calendar, account: Account): string | null {
    const owner = c.owner;
    if (!owner?.address || owner.address.toLowerCase() === account.email.toLowerCase()) return null;
    return owner.name || owner.address;
  }

  /** Your own calendars (not someone else's shared with you) can be renamed or deleted. */
  function owned(c: Calendar, account: Account): boolean {
    return c.can_edit && !sharedBy(c, account);
  }

  /** Accounts whose calendars can be added, renamed and deleted from here
   *  (Zoho's CalDAV can't; Gmail's calendars aren't in Tokushi yet). */
  function managesCalendars(account: Account): boolean {
    return account.provider === 'outlook' || account.provider === 'imap';
  }

  /** Calendars over CalDAV, with the account's password. */
  function usesCalDav(account: Account): boolean {
    return (account.provider === 'zoho' || account.provider === 'imap') && account.config.auth === 'password';
  }

  function openAccountSettings(account: Account) {
    uiStore.openSettings({ type: 'account', accountId: account.id });
  }

  // Import events: a calendar file (.ics) from this computer.
  let fileInput = $state<HTMLInputElement | null>(null);
  /** The calendar it was asked for from (its menu), else chosen in the dialog. */
  let importInto: Calendar | undefined;

  function pickFile(into?: Calendar) {
    importInto = into;
    fileInput?.click();
  }

  function onFilePicked(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (file) importStore.fromFile(file, importInto);
  }

  function calendarMenu(e: MouseEvent, c: Calendar, account: Account) {
    const items: MenuItem[] = [
      { label: calendarStore.isShown(c) ? 'Hide' : 'Show', action: () => calendarStore.toggle(c) },
      { label: 'Show only this calendar', action: () => calendarStore.showOnly(c) },
      { label: 'Show all calendars', disabled: calendarStore.hidden.size === 0, action: () => calendarStore.showAll() },
      { kind: 'separator' },
      {
        kind: 'colors',
        label: 'Color',
        value: calendarStore.colors[`${c.account_id}/${c.id}`] ?? null,
        colors: CALENDAR_COLORS,
        pick: color => calendarStore.setColor(c, color),
      },
    ];
    if (c.can_edit) {
      items.push({ kind: 'separator' }, { label: 'Import events…', icon: 'calendar', action: () => pickFile(c) });
    }
    if (owned(c, account) && managesCalendars(account)) {
      items.push(
        { kind: 'separator' },
        { label: 'Rename…', icon: 'pencil', action: () => (calendarStore.dialog = { kind: 'rename', accountId: account.id, calendar: c }) },
        {
          label: 'Delete calendar…',
          icon: 'trash',
          danger: true,
          disabled: c.is_default,
          action: () => (calendarStore.dialog = { kind: 'delete', accountId: account.id, calendar: c }),
        },
      );
    }
    contextMenu.open(e, items);
  }

  function accountMenu(e: MouseEvent, account: Account) {
    contextMenu.open(e, [
      { label: 'New calendar…', icon: 'calendar', action: () => (calendarStore.dialog = { kind: 'new', accountId: account.id }) },
      { label: 'Sync calendars', icon: 'refresh', action: () => api.syncCalendars(account.id).catch(err => console.error(err)) },
    ]);
  }
</script>

<div class="cal-side-head">
  <ModeSwitcher />
  <!-- As in the mail sidebar: new (an event here). -->
  <div class="head-actions">
    <button
      class="head-btn"
      title="New event"
      aria-label="New event"
      disabled={eventEditor.writable().length === 0}
      onclick={() => eventEditor.openNew()}
    >
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M11 4H4a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"/>
        <path d="M18.5 2.5a2.121 2.121 0 0 1 3 3L12 15l-4 1 1-4 9.5-9.5z"/>
      </svg>
    </button>
  </div>
</div>

<div class="cal-side-top">
  <button class="new-event" disabled={eventEditor.writable().length === 0} onclick={() => eventEditor.openNew()}>
    <Icon name="pencil" size={13} /> New event
  </button>
  <MiniMonth
    selected={calendarStore.days.some(d => sameDay(d, calendarStore.anchor)) ? calendarStore.anchor : calendarStore.days[0]}
    shown={calendarStore.days}
    onpick={(d) => calendarStore.goTo(d)}
  />
</div>

<div class="cal-list">
  {#each byAccount as { account, calendars, status } (account.id)}
    {@const open = !calendarStore.collapsed.has(account.id)}
    <section class="acct">
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="acct-head"
        oncontextmenu={(e) => managesCalendars(account) && calendars.length > 0 && accountMenu(e, account)}
      >
        <button
          class="acct-toggle"
          title={account.email}
          aria-expanded={open}
          onclick={() => calendarStore.toggleCollapsed(account.id)}
        >
          <AccountIcon {account} />
          <span class="acct-email">{accountStore.name(account)}</span>
          <span class="acct-chevron" class:closed={!open}><Icon name="arrowDown" size={10} strokeWidth={2.5} /></span>
        </button>
        {#if managesCalendars(account) && calendars.length > 0}
          <button class="acct-add" title="New calendar" aria-label="New calendar in {accountStore.name(account)}" onclick={() => (calendarStore.dialog = { kind: 'new', accountId: account.id })}>
            <Icon name="folderPlus" size={12} />
          </button>
        {/if}
        {#if status?.syncing}
          <span class="acct-spin" aria-label="Syncing"><Icon name="refresh" size={11} /></span>
        {/if}
      </div>

      {#if status?.error?.kind === 'auth' && account.provider === 'outlook'}
        <div class="notice">
          <p>Tokushi needs your permission to read this account's calendars.</p>
          <button class="notice-btn" disabled={signingIn !== null} onclick={() => signIn(account)}>
            {signingIn === account.id ? 'Waiting for sign-in…' : 'Sign in again'}
          </button>
          {#if signInError && signingIn === null}<p class="notice-error">{signInError}</p>{/if}
        </div>
      {:else if status?.error?.kind === 'auth' && usesCalDav(account)}
        <div class="notice">
          <p>The calendar server didn't accept this account's password.</p>
          <button class="notice-btn" onclick={() => openAccountSettings(account)}>Account settings</button>
        </div>
      {:else if status?.error && calendars.length === 0}
        <p class="muted" title={status.error.message}>Calendars couldn't be loaded.</p>
        {#if usesCalDav(account)}
          <button class="link-btn" onclick={() => openAccountSettings(account)}>Set the calendar address</button>
        {/if}
      {/if}

      {#if open}
      {#each calendars as c (c.id)}
        {@const shown = calendarStore.isShown(c)}
        {@const owner = sharedBy(c, account)}
        <button
          class="cal-row"
          class:hidden-cal={!shown}
          role="checkbox"
          aria-checked={shown}
          title={owner ? `${c.name} (shared by ${owner})` : c.name}
          onclick={() => calendarStore.toggle(c)}
          oncontextmenu={(e) => calendarMenu(e, c, account)}
        >
          <span class="swatch" style:--cal={calendarStore.colorOf(c)} class:on={shown}>
            {#if shown}<Icon name="check" size={10} strokeWidth={3} />{/if}
          </span>
          <span class="cal-name">{c.name}</span>
          {#if owner}<span class="cal-owner">{owner}</span>{/if}
        </button>
      {:else}
        {#if account.provider === 'gmail'}
          <p class="muted">Gmail calendars come with Sign in with Google (planned).</p>
        {:else if !usesCalDav(account) && account.provider !== 'outlook'}
          <p class="muted">Calendars for this kind of account aren't supported yet.</p>
        {:else if !status?.error}
          {#if status?.syncing || !status}
            <p class="muted">Loading calendars…</p>
          {:else if usesCalDav(account)}
            <p class="muted">No calendar server found.</p>
            <button class="link-btn" onclick={() => openAccountSettings(account)}>Set the calendar address</button>
          {:else}
            <p class="muted">No calendars.</p>
          {/if}
        {/if}
      {/each}
      {/if}
    </section>
  {/each}

  {#if accountStore.calendarAccounts.length === 0}
    <p class="muted">{accountStore.accounts.length === 0 ? 'Add an account to see its calendars.' : 'No accounts are used for calendars.'}</p>
  {:else if eventEditor.writable().length > 0}
    <button class="import-btn" title="Add the events in a calendar file (.ics)" onclick={() => pickFile()}>
      <Icon name="calendar" size={13} /> Import events…
    </button>
  {/if}
  <input bind:this={fileInput} type="file" accept=".ics,.ical,text/calendar" hidden onchange={onFilePicked} />
</div>

<SidebarFooter />

<style>
  .cal-side-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 48px;
    padding: 0 6px 0 12px;
    flex-shrink: 0;
    border-bottom: 1px solid var(--border-subtle);
  }

  .cal-side-top {
    padding-top: 10px;
    border-bottom: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }

  .new-event {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    width: calc(100% - 20px);
    height: 32px;
    margin: 0 10px 8px;
    border: none;
    border-radius: 7px;
    background: var(--accent);
    color: var(--on-accent);
    font: inherit;
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
  }

  .new-event:hover:not(:disabled) {
    background: var(--accent-hover);
  }

  .new-event:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .head-actions {
    display: flex;
    align-items: center;
    gap: 2px;
  }

  .head-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 26px;
    height: 26px;
    padding: 0;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--text-tertiary);
    cursor: pointer;
    transition: background 80ms, color 80ms;
  }

  .head-btn:hover {
    background: var(--bg-overlay);
    color: var(--text-secondary);
  }

  .head-btn:disabled {
    opacity: 0.35;
    cursor: not-allowed;
  }

  .cal-list {
    flex: 1;
    overflow-y: auto;
    /* Same as the mail sidebar's account list. */
    padding: 6px 0 16px;
  }


  .acct-head {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 0 4px 2px 0;
  }

  .acct-toggle {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 4px 4px 4px 8px;
    border: none;
    border-radius: 5px;
    background: transparent;
    color: var(--text-primary);
    font: inherit;
    font-size: var(--text-xs);
    font-weight: var(--weight-medium);
    text-align: left;
    cursor: pointer;
  }

  .acct-toggle:hover {
    background: var(--bg-overlay);
  }


  .acct-email {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .acct-chevron {
    display: flex;
    margin-left: auto;
    color: var(--text-tertiary);
    transition: transform 120ms;
  }

  .acct-chevron.closed {
    transform: rotate(-90deg);
  }

  .acct-add {
    width: 20px;
    height: 20px;
    display: flex;
    align-items: center;
    justify-content: center;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--text-tertiary);
    cursor: pointer;
    opacity: 0;
  }

  .acct-head:hover .acct-add,
  .acct-add:focus-visible {
    opacity: 1;
  }

  .acct-add:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .acct-spin {
    display: flex;
    animation: spin 0.9s linear infinite;
  }

  @keyframes spin {
    to { transform: rotate(360deg); }
  }

  /* Lined up with the mail sidebar's folders (icon, then name). */
  .cal-row {
    display: flex;
    align-items: center;
    gap: 7px;
    width: calc(100% - 20px);
    min-height: 24px;
    margin: 1px 0 1px 20px;
    padding: 3px 8px 3px 4px;
    border: none;
    border-radius: 6px;
    background: transparent;
    color: var(--text-primary);
    font: inherit;
    font-size: var(--text-sm);
    text-align: left;
    cursor: pointer;
  }

  .cal-row:hover {
    background: var(--bg-overlay);
  }

  .hidden-cal .cal-name {
    color: var(--text-tertiary);
  }

  .swatch {
    width: 14px;
    height: 14px;
    flex-shrink: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: 4px;
    border: 1.5px solid var(--cal);
    color: #fff;
  }

  .swatch.on {
    background: var(--cal);
  }

  .cal-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .cal-owner {
    max-width: 45%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 11px;
    color: var(--text-tertiary);
  }

  .muted {
    margin: 2px 8px 4px;
    font-size: 12px;
    color: var(--text-tertiary);
  }

  .notice {
    margin: 2px 6px 6px;
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--accent-dim);
    border: 1px solid var(--accent-border);
    font-size: 12px;
    color: var(--text-primary);
  }

  .notice p {
    margin: 0 0 6px;
  }

  .notice-btn {
    height: 26px;
    padding: 0 10px;
    border: none;
    border-radius: 6px;
    background: var(--accent);
    color: var(--on-accent);
    font: inherit;
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
  }

  .import-btn {
    display: flex;
    align-items: center;
    gap: 8px;
    width: calc(100% - 16px);
    margin: 10px 8px 0;
    padding: 6px 8px;
    border: none;
    border-radius: 6px;
    background: none;
    color: var(--text-secondary);
    font: inherit;
    font-size: 12.5px;
    cursor: pointer;
  }

  .import-btn:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .link-btn {
    margin: 0 8px 6px;
    padding: 0;
    border: none;
    background: none;
    color: var(--accent);
    font: inherit;
    font-size: 12px;
    cursor: pointer;
  }

  .link-btn:hover {
    text-decoration: underline;
  }

  .notice-btn:disabled {
    opacity: 0.7;
    cursor: default;
  }

  .notice-error {
    margin: 6px 0 0 !important;
    color: var(--color-error);
  }
</style>

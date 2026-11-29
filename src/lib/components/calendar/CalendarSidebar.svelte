<script lang="ts">
  // Mini month and every account's calendars (show / hide, colour).
  import MiniMonth from './MiniMonth.svelte';
  import ModeSwitcher from '../layout/ModeSwitcher.svelte';
  import Icon from '../ui/Icon.svelte';
  import { api, errorMessage, type Account, type Calendar } from '$lib/api';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { calendarStore, CALENDAR_COLORS } from '$lib/stores/calendar.svelte';
  import { contextMenu, type MenuItem } from '$lib/stores/contextMenu.svelte';
  import { sameDay } from '$lib/calendar/dates';
  import { eventEditor } from '$lib/stores/eventEditor.svelte';

  const byAccount = $derived(
    accountStore.accounts.map(account => ({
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
    if (owned(c, account) && account.provider === 'outlook') {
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
        oncontextmenu={(e) => account.provider === 'outlook' && calendars.length > 0 && accountMenu(e, account)}
      >
        <button
          class="acct-toggle"
          title={account.email}
          aria-expanded={open}
          onclick={() => calendarStore.toggleCollapsed(account.id)}
        >
          <span class="acct-avatar">{account.email[0].toUpperCase()}</span>
          <span class="acct-email">{account.email}</span>
          <span class="acct-chevron" class:closed={!open}><Icon name="arrowDown" size={10} strokeWidth={2.5} /></span>
        </button>
        {#if account.provider === 'outlook' && calendars.length > 0}
          <button class="acct-add" title="New calendar" aria-label="New calendar in {account.email}" onclick={() => (calendarStore.dialog = { kind: 'new', accountId: account.id })}>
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
      {:else if status?.error && calendars.length === 0}
        <p class="muted" title={status.error.message}>Calendars couldn't be loaded.</p>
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
        {#if account.provider !== 'outlook'}
          <p class="muted">Calendars for this kind of account aren't supported yet.</p>
        {:else if !status?.error}
          <p class="muted">{status?.syncing || !status ? 'Loading calendars…' : 'No calendars.'}</p>
        {/if}
      {/each}
      {/if}
    </section>
  {/each}

  {#if accountStore.accounts.length === 0}
    <p class="muted">Add an account to see its calendars.</p>
  {/if}
</div>

<style>
  .cal-side-head {
    display: flex;
    align-items: center;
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

  .cal-list {
    flex: 1;
    overflow-y: auto;
    padding: 6px 6px 16px;
  }

  .acct {
    padding-top: 8px;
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
    height: 28px;
    padding: 0 6px;
    border: none;
    border-radius: 6px;
    background: transparent;
    color: var(--text-primary);
    font: inherit;
    font-size: 12.5px;
    text-align: left;
    cursor: pointer;
  }

  .acct-toggle:hover {
    background: var(--bg-overlay);
  }

  .acct-avatar {
    width: 18px;
    height: 18px;
    flex-shrink: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: 50%;
    background: var(--accent-dim);
    color: var(--accent);
    font-size: 10px;
    font-weight: 700;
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

  .cal-row {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    min-height: 28px;
    padding: 3px 8px;
    border: none;
    border-radius: 6px;
    background: transparent;
    color: var(--text-primary);
    font: inherit;
    font-size: 12.5px;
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

  .notice-btn:disabled {
    opacity: 0.7;
    cursor: default;
  }

  .notice-error {
    margin: 6px 0 0 !important;
    color: var(--color-error);
  }
</style>

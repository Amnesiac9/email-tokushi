<script lang="ts">
  import { onMount } from 'svelte';
  import { api, type WindowSupport } from '$lib/api';
  import { settingsStore, type GeneralSettings } from '$lib/stores/settings.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';

  type Preview = 'full' | 'subject' | 'count';
  type TrayDot = 'new' | 'unread';

  let support = $state<WindowSupport | null>(null);
  onMount(() => {
    api.windowSupport().then(s => (support = s)).catch(e => console.error('Failed to read window support:', e));
  });

  const noTray = $derived(support !== null && !support.tray);
  const on = $derived(settingsStore.general.notifyNewMail);
</script>

<div class="panel">
  <h2 class="panel-title">Notifications</h2>

  <section class="setting-group">
    <h3 class="group-title">New mail</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Desktop notifications</span>
        <span class="setting-desc">
          Show a notification when mail arrives in an Inbox. Ignored if the window is already focused.
        </span>
      </div>
      <div class="setting-control">
        <label class="settings-toggle">
          <input
            type="checkbox"
            checked={on}
            onchange={(e) => settingsStore.setGeneral({ notifyNewMail: (e.target as HTMLInputElement).checked })}
          />
          <span class="settings-toggle-track"></span>
        </label>
      </div>
    </div>
    <div class="setting-row" class:disabled={!on}>
      <div class="setting-info">
        <span class="setting-label">Show in notifications</span>
        <span class="setting-desc">Less detail keeps your mail private when others can see your screen.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.notificationPreview}
          disabled={!on}
          onchange={(e) => settingsStore.setGeneral({ notificationPreview: (e.target as HTMLSelectElement).value as Preview })}
        >
          <option value="full">Sender, subject and preview</option>
          <option value="subject">Sender and subject</option>
          <option value="count">Only how many arrived</option>
        </select>
      </div>
    </div>
    {#if import.meta.env.DEV || support?.away_detection}
      <div class="setting-row" class:disabled={!on}>
        <div class="setting-info">
          <label class="setting-label" for="away-notifications">While you’re away</label>
          <span class="setting-desc" id="away-description">
            Applies when Windows is locked or idle for 5 minutes and for 10 seconds after you return.
            {#if settingsStore.general.awayNotifications === 'summary'}
              The summary includes new mail that’s still unread across your accounts.
            {/if}
          </span>
        </div>
        <div class="setting-control">
          <select
            id="away-notifications"
            aria-describedby="away-description"
            class="select-input"
            value={settingsStore.general.awayNotifications}
            disabled={!on}
            onchange={(e) => settingsStore.setGeneral({ awayNotifications: e.currentTarget.value as GeneralSettings['awayNotifications'] })}
          >
            <option value="summary">One summary on return</option>
            <option value="skip">Skip notifications</option>
            <option value="usual">Notify as usual</option>
          </select>
        </div>
      </div>
    {/if}
  </section>

  {#if accountStore.mailAccounts.length > 1}
    <section class="setting-group">
      <h3 class="group-title">Accounts</h3>
      <p class="group-desc">Enable to show mail notifications and tray dot for unread mail.</p>
      {#each accountStore.mailAccounts as account (account.id)}
        <div class="setting-row">
          <div class="setting-info">
            <span class="setting-label">{accountStore.name(account)}</span>
          </div>
          <div class="setting-control">
            <label class="settings-toggle">
              <input
                type="checkbox"
                checked={settingsStore.getAccountSettings(account.id).notify}
                onchange={(e) => settingsStore.setAccountSettings(account.id, { notify: (e.target as HTMLInputElement).checked })}
              />
              <span class="settings-toggle-track"></span>
            </label>
          </div>
        </div>
      {/each}
    </section>
  {/if}

  <section class="setting-group">
    <h3 class="group-title">Tray icon</h3>
    {#if noTray}
      <p class="group-desc">There's no tray icon on this desktop.</p>
    {/if}
    <div class="setting-row" class:disabled={noTray}>
      <div class="setting-info">
        <span class="setting-label">Dot for unread mail</span>
        <span class="setting-desc">
          A red dot on the tray icon for unread Inbox mail{accountStore.mailAccounts.length > 1
            ? ' (in the accounts turned on above)'
            : ''}.
        </span>
      </div>
      <div class="setting-control">
        <label class="settings-toggle">
          <input
            type="checkbox"
            checked={settingsStore.general.trayUnread}
            disabled={noTray}
            onchange={(e) => settingsStore.setGeneral({ trayUnread: (e.target as HTMLInputElement).checked })}
          />
          <span class="settings-toggle-track"></span>
        </label>
      </div>
    </div>
    <div class="setting-row" class:disabled={noTray || !settingsStore.general.trayUnread}>
      <div class="setting-info">
        <span class="setting-label">Show the dot</span>
        <span class="setting-desc">
          {settingsStore.general.trayDot === 'new'
            ? "When mail arrives while Tokushi's window isn't focused. Cleared on focus."
            : 'Whenever an Inbox has any unread mail.'}
        </span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.trayDot}
          disabled={noTray || !settingsStore.general.trayUnread}
          onchange={(e) => settingsStore.setGeneral({ trayDot: (e.target as HTMLSelectElement).value as TrayDot })}
        >
          <option value="new">For new mail</option>
          <option value="unread">For any unread mail</option>
        </select>
      </div>
    </div>
  </section>

  <section class="setting-group">
    <h3 class="group-title">Calendar</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Event reminders</span>
        <span class="setting-desc">Show a notification when an event's reminder is due (events in your own calendars).</span>
      </div>
      <div class="setting-control">
        <label class="settings-toggle">
          <input
            type="checkbox"
            checked={settingsStore.general.eventReminders}
            onchange={(e) => settingsStore.setGeneral({ eventReminders: (e.target as HTMLInputElement).checked })}
          />
          <span class="settings-toggle-track"></span>
        </label>
      </div>
    </div>
  </section>
</div>

<style>
  @import '../settings-shared.css';

  .setting-row.disabled {
    opacity: 0.45;
    pointer-events: none;
  }
</style>

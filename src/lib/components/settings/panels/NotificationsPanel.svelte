<script lang="ts">
  import { onMount } from 'svelte';
  import { api, type WindowSupport } from '$lib/api';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';

  type Preview = 'full' | 'subject' | 'count';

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
          Show a notification when mail arrives in an Inbox, unless Tokushi's window is in front. Clicking
          it opens the message.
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
  </section>

  {#if accountStore.accounts.length > 1}
    <section class="setting-group">
      <h3 class="group-title">Accounts</h3>
      <p class="group-desc">Accounts whose new mail shows notifications and counts toward the tray icon's dot.</p>
      {#each accountStore.accounts as account (account.id)}
        <div class="setting-row">
          <div class="setting-info">
            <span class="setting-label">{account.email}</span>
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
          A red dot on the tray icon while an Inbox has unread mail{accountStore.accounts.length > 1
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
  </section>
</div>

<style>
  @import '../settings-shared.css';

  .setting-row.disabled {
    opacity: 0.45;
    pointer-events: none;
  }
</style>

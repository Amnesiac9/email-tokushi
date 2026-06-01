<script lang="ts">
  import { settingsStore } from '$lib/stores/settings.svelte';
</script>

<div class="panel">
  <h2 class="panel-title">Notifications</h2>

  <section class="setting-group">
    <h3 class="group-title">Desktop notifications</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Enable desktop notifications</span>
        <span class="setting-desc">Show a notification when new mail arrives.</span>
      </div>
      <div class="setting-control">
        <label class="settings-toggle">
          <input
            type="checkbox"
            checked={settingsStore.general.notificationsEnabled}
            onchange={(e) => settingsStore.setGeneral({ notificationsEnabled: (e.target as HTMLInputElement).checked })}
          />
          <span class="settings-toggle-track"></span>
        </label>
      </div>
    </div>
    <div class="setting-row" class:disabled={!settingsStore.general.notificationsEnabled}>
      <div class="setting-info">
        <span class="setting-label">Notification preview</span>
        <span class="setting-desc">How much information to show in the notification.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.notificationPreview}
          disabled={!settingsStore.general.notificationsEnabled}
          onchange={(e) => settingsStore.setGeneral({ notificationPreview: (e.target as HTMLSelectElement).value as 'full' | 'subject' | 'count' })}
        >
          <option value="full">Sender, subject &amp; preview</option>
          <option value="subject">Sender &amp; subject only</option>
          <option value="count">New mail count only</option>
        </select>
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

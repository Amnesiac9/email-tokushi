<script lang="ts">
  import { settingsStore, type AppTheme, type EmailTheme } from '$lib/stores/settings.svelte';
</script>

<div class="panel">
  <h2 class="panel-title">Appearance</h2>

  <section class="setting-group">
    <h3 class="group-title">Theme</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">App theme</span>
        <span class="setting-desc">Light, dark, or follow your system's dark mode setting.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.appTheme}
          onchange={(e) => settingsStore.setGeneral({ appTheme: (e.target as HTMLSelectElement).value as AppTheme })}
        >
          <option value="system">System</option>
          <option value="light">Light</option>
          <option value="dark">Dark</option>
        </select>
      </div>
    </div>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Email theme</span>
        <span class="setting-desc">Match the app, always show emails as sent (light), or always darken them.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.emailTheme}
          onchange={(e) => settingsStore.setGeneral({ emailTheme: (e.target as HTMLSelectElement).value as EmailTheme })}
        >
          <option value="app">Match app</option>
          <option value="light">Light</option>
          <option value="dark">Dark</option>
        </select>
      </div>
    </div>
  </section>

  <section class="setting-group">
    <h3 class="group-title">Message list</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Compact list</span>
        <span class="setting-desc">Reduce padding between message rows for a denser view.</span>
      </div>
      <div class="setting-control">
        <label class="settings-toggle">
          <input
            type="checkbox"
            checked={settingsStore.general.compactList}
            onchange={(e) => settingsStore.setGeneral({ compactList: (e.target as HTMLInputElement).checked })}
          />
          <span class="settings-toggle-track"></span>
        </label>
      </div>
    </div>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Date format</span>
        <span class="setting-desc">How message timestamps appear in the list.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.dateFormat}
          onchange={(e) => settingsStore.setGeneral({ dateFormat: (e.target as HTMLSelectElement).value as 'relative' | 'absolute' })}
        >
          <option value="relative">Relative (3:42 PM, Thu 3:42 PM, May 28)</option>
          <option value="absolute">Absolute (May 31 at 2:30 PM)</option>
        </select>
      </div>
    </div>
  </section>
</div>

<style>
  @import '../settings-shared.css';
</style>

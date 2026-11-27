<script lang="ts">
  import { settingsStore } from '$lib/stores/settings.svelte';

  const markReadOptions = [
    { value:  0, label: 'Instantly' },
    { value:  2, label: 'After 2 seconds' },
    { value:  5, label: 'After 5 seconds' },
    { value: -1, label: 'Never' },
  ];

  const previewOptions = [
    { value: 1, label: '1 line' },
    { value: 2, label: '2 lines' },
    { value: 3, label: '3 lines' },
  ];
</script>

<div class="panel">
  <h2 class="panel-title">Reading</h2>

  <section class="setting-group">
    <h3 class="group-title">Mark as read</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Mark messages as read automatically</span>
        <span class="setting-desc">When you open a message, mark it as read after a delay.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.markReadAfter}
          onchange={(e) => settingsStore.setGeneral({ markReadAfter: Number((e.target as HTMLSelectElement).value) })}
        >
          {#each markReadOptions as opt}
            <option value={opt.value}>{opt.label}</option>
          {/each}
        </select>
      </div>
    </div>
  </section>

  <section class="setting-group">
    <h3 class="group-title">Message list</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Preview lines</span>
        <span class="setting-desc">Number of preview lines shown per message in the list.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.previewLines}
          onchange={(e) => settingsStore.setGeneral({ previewLines: Number((e.target as HTMLSelectElement).value) })}
        >
          {#each previewOptions as opt}
            <option value={opt.value}>{opt.label}</option>
          {/each}
        </select>
      </div>
    </div>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Compact list</span>
        <span class="setting-desc">Reduce padding between message rows.</span>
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
        <span class="setting-desc">How message timestamps are displayed.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.dateFormat}
          onchange={(e) => settingsStore.setGeneral({ dateFormat: (e.target as HTMLSelectElement).value as 'relative' | 'absolute' })}
        >
          <option value="relative">Relative (3:42 PM, Thu 3:42 PM, May 28)</option>
          <option value="absolute">Absolute (May 31)</option>
        </select>
      </div>
    </div>
  </section>
</div>

<style>
  @import '../settings-shared.css';
</style>

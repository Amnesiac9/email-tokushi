<script lang="ts">
  import { settingsStore } from '$lib/stores/settings.svelte';
</script>

<div class="panel">
  <h2 class="panel-title">Composing</h2>

  <section class="setting-group">
    <h3 class="group-title">Format</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Default format for new emails</span>
        <span class="setting-desc">Format used when composing a new message.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.defaultFormat}
          onchange={(e) => settingsStore.setGeneral({ defaultFormat: (e.target as HTMLSelectElement).value as 'html' | 'plaintext' })}
        >
          <option value="html">Rich text (HTML)</option>
          <option value="plaintext">Plain text</option>
        </select>
      </div>
    </div>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Default format for replies</span>
        <span class="setting-desc">Format used when replying to a message.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.replyFormat}
          onchange={(e) => settingsStore.setGeneral({ replyFormat: (e.target as HTMLSelectElement).value as 'same' | 'html' })}
        >
          <option value="same">Same as original</option>
          <option value="html">Always rich text</option>
        </select>
      </div>
    </div>
  </section>

  <section class="setting-group">
    <h3 class="group-title">Emoji</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Turn emoticons into emoji</span>
        <span class="setting-desc">Typing :) gives 🙂, :D gives 😀, ;) gives 😉, &lt;3 gives ❤️ and so on. Backspace right after puts the text back.</span>
      </div>
      <div class="setting-control">
        <label class="settings-toggle">
          <input
            type="checkbox"
            checked={settingsStore.general.autoEmoji}
            onchange={(e) => settingsStore.setGeneral({ autoEmoji: (e.target as HTMLInputElement).checked })}
          />
          <span class="settings-toggle-track"></span>
        </label>
      </div>
    </div>
  </section>

  <section class="setting-group">
    <h3 class="group-title">Auto-save</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Upload interval</span>
        <span class="setting-desc">Drafts are saved on this computer as you type; this is how often they're uploaded to your Drafts folder while you write. Closing a draft uploads it right away.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.autoSaveInterval}
          onchange={(e) => settingsStore.setGeneral({ autoSaveInterval: Number((e.target as HTMLSelectElement).value) })}
        >
          <option value={15}>Every 15 seconds</option>
          <option value={30}>Every 30 seconds</option>
          <option value={60}>Every 60 seconds</option>
        </select>
      </div>
    </div>
  </section>
</div>

<style>
  @import '../settings-shared.css';
</style>

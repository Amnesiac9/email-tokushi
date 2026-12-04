<script lang="ts">
  import { settingsStore, UI_SCALES, type AppTheme, type EmailTheme } from '$lib/stores/settings.svelte';
  import { THEMES, themeOption } from '$lib/themes';

  const switchers: { value: 'title' | 'icons' | 'rail'; label: string }[] = [
    { value: 'title', label: 'Title menu' },
    { value: 'icons', label: 'Title icons' },
    { value: 'rail',  label: 'Icon bar' },
  ];
  const accountIcons: { value: 'logos' | 'letters' | 'none'; label: string }[] = [
    { value: 'logos',   label: 'Logos' },
    { value: 'letters', label: 'Letters' },
    { value: 'none',    label: 'None' },
  ];

  const modes: { value: AppTheme; label: string }[] = [
    { value: 'system', label: 'System' },
    { value: 'light',  label: 'Light' },
    { value: 'dark',   label: 'Dark' },
  ];
</script>

<div class="panel">
  <h2 class="panel-title">Appearance</h2>

  <section class="setting-group">
    <h3 class="group-title">Theme</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Mode</span>
        <span class="setting-desc">Light, dark, or follow your system's dark mode setting.</span>
      </div>
      <div class="setting-control">
        <div class="segmented" role="radiogroup" aria-label="Mode">
          {#each modes as m (m.value)}
            <button
              type="button"
              role="radio"
              aria-checked={settingsStore.general.appTheme === m.value}
              class:active={settingsStore.general.appTheme === m.value}
              onclick={() => settingsStore.setGeneral({ appTheme: m.value })}
            >{m.label}</button>
          {/each}
        </div>
      </div>
    </div>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Color theme</span>
        <span class="setting-desc">Tints the app's surfaces and accent color, in light and dark.</span>
      </div>
      <div class="setting-control">
        <div class="swatches" role="radiogroup" aria-label="Color theme">
          {#each THEMES as t (t.id)}
            <button
              type="button"
              role="radio"
              class="swatch"
              aria-checked={settingsStore.general.colorTheme === t.id}
              aria-label={t.label}
              title={t.label}
              class:active={settingsStore.general.colorTheme === t.id}
              style:--sw-1={t.swatch[0]}
              style:--sw-2={t.swatch[1]}
              onclick={() => settingsStore.setGeneral({ colorTheme: t.id })}
            ></button>
          {/each}
        </div>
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
    <h3 class="group-title">Layout</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">UI size</span>
        <span class="setting-desc">Makes text, icons and spacing larger across the app, emails included. Ctrl+= and Ctrl+- change it, Ctrl+0 resets it.</span>
      </div>
      <div class="setting-control">
        <div class="segmented" role="radiogroup" aria-label="UI size">
          {#each UI_SCALES as s (s.value)}
            <button
              type="button"
              role="radio"
              aria-checked={settingsStore.general.uiScale === s.value}
              class:active={settingsStore.general.uiScale === s.value}
              onclick={() => settingsStore.setGeneral({ uiScale: s.value })}
            >{s.label}</button>
          {/each}
        </div>
      </div>
    </div>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Mail and Calendar switch</span>
        <span class="setting-desc">Switch with a menu on the sidebar's title ("Mailboxes"), with icons in place of that title, or with icons down the left edge. Ctrl+1 and Ctrl+2 work any way.</span>
      </div>
      <div class="setting-control">
        <div class="segmented" role="radiogroup" aria-label="Mail and Calendar switch">
          {#each switchers as s (s.value)}
            <button
              type="button"
              role="radio"
              aria-checked={settingsStore.general.modeSwitcher === s.value}
              class:active={settingsStore.general.modeSwitcher === s.value}
              onclick={() => settingsStore.setGeneral({ modeSwitcher: s.value })}
            >{s.label}</button>
          {/each}
        </div>
      </div>
    </div>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Account icons</span>
        <span class="setting-desc">Next to each account in the sidebars and Settings: the provider's logo, the first letter of its name in a color of its own (right-click the account to change it), or none.</span>
      </div>
      <div class="setting-control">
        <div class="segmented" role="radiogroup" aria-label="Account icons">
          {#each accountIcons as s (s.value)}
            <button
              type="button"
              role="radio"
              aria-checked={settingsStore.general.accountIcons === s.value}
              class:active={settingsStore.general.accountIcons === s.value}
              onclick={() => settingsStore.setGeneral({ accountIcons: s.value })}
            >{s.label}</button>
          {/each}
        </div>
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
        <span class="setting-label">Sender icons</span>
        <span class="setting-desc">A round icon with the sender's initials beside each message, in a soft color of their own, as Outlook shows.</span>
      </div>
      <div class="setting-control">
        <label class="settings-toggle">
          <input
            type="checkbox"
            checked={settingsStore.general.senderAvatars}
            onchange={(e) => settingsStore.setGeneral({ senderAvatars: (e.target as HTMLInputElement).checked })}
          />
          <span class="settings-toggle-track"></span>
        </label>
      </div>
    </div>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Tags in the list</span>
        <span class="setting-desc">A tag icon in the row's corner, or each tag's name as a coloured chip before the preview, as Outlook shows categories.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.tagStyle}
          onchange={(e) => settingsStore.setGeneral({ tagStyle: (e.target as HTMLSelectElement).value as 'icon' | 'chips' })}
        >
          <option value="icon">Icon</option>
          <option value="chips">Chips</option>
        </select>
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

  .segmented {
    display: inline-flex;
    padding: 2px;
    gap: 2px;
    border-radius: 7px;
    background: var(--bg-inset);
    border: 1px solid var(--border-muted);
  }
  .segmented button {
    padding: 4px 12px;
    border: none;
    border-radius: 5px;
    background: transparent;
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--text-sm);
    cursor: pointer;
  }
  .segmented button:hover { color: var(--text-primary); }
  .segmented button.active {
    background: var(--bg-overlay);
    color: var(--text-primary);
    box-shadow: var(--shadow-sm);
  }

  .swatches {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    justify-content: flex-end;
  }
  .swatch {
    position: relative;
    width: 24px;
    height: 24px;
    padding: 0;
    border-radius: 6px;
    border: 2px solid var(--border-muted);
    overflow: hidden;
    cursor: pointer;
    background: linear-gradient(135deg, var(--sw-1) 0% 50%, var(--sw-2) 50% 100%);
  }
  .swatch:hover { border-color: var(--border-strong); }
  .swatch.active {
    border-color: var(--text-primary);
    box-shadow: 0 0 0 2px var(--accent-dim);
  }
  .segmented button:focus-visible,
  .swatch:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
</style>

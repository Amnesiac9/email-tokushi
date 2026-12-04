<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { Editor } from '@tiptap/core';
  import StarterKit from '@tiptap/starter-kit';
  import { TextStyle } from '@tiptap/extension-text-style';
  import Color from '@tiptap/extension-color';
  import FontFamily from '@tiptap/extension-font-family';
  import Image from '@tiptap/extension-image';
  import Link from '@tiptap/extension-link';
  import Placeholder from '@tiptap/extension-placeholder';
  import Underline from '@tiptap/extension-underline';
  import Modal from '$lib/components/ui/Modal.svelte';
  import ColorPicker from '$lib/components/compose/ColorPicker.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
  import { api, errorMessage, type SyncLookback, type SyncMode } from '$lib/api';
  import { syncStore } from '$lib/stores/sync.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { calendarStore } from '$lib/stores/calendar.svelte';
  import AccountIcon from '$lib/components/ui/AccountIcon.svelte';
  import { SOFT_COLORS } from '$lib/avatars';
  import { colorPicker } from '$lib/stores/colorPicker.svelte';

  let { accountId }: { accountId: string } = $props();

  const account      = $derived(accountStore.accounts.find(a => a.id === accountId));
  const acctSettings = $derived(settingsStore.getAccountSettings(accountId));

  /** Delay sending choices (seconds). */
  const SEND_DELAYS: [number, string][] = [
    [0, "Don't delay"], [5, '5 seconds'], [10, '10 seconds'], [20, '20 seconds'],
    [30, '30 seconds'], [60, '1 minute'], [120, '2 minutes'], [300, '5 minutes'],
  ];

  // ── Phishing reports ────────────────────────────────────────────────────────
  let reportToError = $state<string | null>(null);
  $effect(() => {
    void accountId;
    reportToError = null;
  });

  /** Plain addresses, separated by commas or semicolons. */
  function validAddresses(value: string): boolean {
    return value.split(/[,;]/).map(a => a.trim()).filter(Boolean)
      .every(a => /^[^\s@<>",;]+@[^\s@<>",;]+\.[^\s@<>",;]+$/.test(a));
  }

  function saveReportTo(value: string) {
    const to = value.trim();
    if (!validAddresses(to)) {
      reportToError = `"${to}" isn't an email address.`;
      return;
    }
    reportToError = null;
    settingsStore.setAccountSettings(accountId, { phishingReportTo: to });
  }

  // ── Signature editor ────────────────────────────────────────────────────────
  let editorEl   = $state<HTMLDivElement | null>(null);
  let editor     = $state<Editor | null>(null);
  let isBold        = $state(false);
  let isItalic      = $state(false);
  let isUnderline   = $state(false);
  let currentColor  = $state<string | null>(null);
  let currentFont   = $state('');
  let showColorPicker  = $state(false);
  let colorBtnEl       = $state<HTMLButtonElement | null>(null);
  let savedSelection   = $state<{ from: number; to: number } | null>(null);
  let saveFeedbackTimer: ReturnType<typeof setTimeout> | null = null;

  const FONTS = [
    { value: '',                              label: 'Default'         },
    { value: 'Arial, sans-serif',             label: 'Arial'           },
    { value: 'Georgia, serif',                label: 'Georgia'         },
    { value: "'Courier New', monospace",      label: 'Courier New'     },
    { value: "'Times New Roman', serif",      label: 'Times New Roman' },
    { value: "'Trebuchet MS', sans-serif",    label: 'Trebuchet MS'    },
  ];

  function refreshStates() {
    if (!editor) return;
    isBold       = editor.isActive('bold');
    isItalic     = editor.isActive('italic');
    isUnderline  = editor.isActive('underline');
    currentColor = editor.getAttributes('textStyle').color ?? null;
    currentFont  = editor.getAttributes('textStyle').fontFamily ?? '';
  }

  function applyColor(color: string | null) {
    if (!editor) return;
    const sel = savedSelection;
    savedSelection = null;
    const chain = editor.chain().focus();
    if (sel) chain.setTextSelection(sel);
    if (color) chain.setColor(color).run();
    else       chain.unsetColor().run();
  }

  function applyFont(e: Event) {
    if (!editor) return;
    const value = (e.target as HTMLSelectElement).value;
    const sel = savedSelection;
    savedSelection = null;
    const chain = editor.chain().focus();
    if (sel) chain.setTextSelection(sel);
    if (value) chain.setFontFamily(value).run();
    else       chain.unsetFontFamily().run();
  }

  function mountEditor() {
    if (!editorEl) return;
    editor?.destroy();
    editor = new Editor({
      element: editorEl,
      extensions: [
        StarterKit,
        Underline,
        TextStyle,
        Color,
        FontFamily,
        Image.configure({ inline: true, allowBase64: true }),
        Link.configure({ openOnClick: false, HTMLAttributes: { rel: 'noopener noreferrer' } }),
        Placeholder.configure({ placeholder: 'Write your signature…' }),
      ],
      content: acctSettings.signature || '',
      editable: true,
      onUpdate({ editor: e }) {
        settingsStore.setAccountSettings(accountId, { signature: e.getHTML() });
      },
      onSelectionUpdate() { refreshStates(); },
      onTransaction()     { refreshStates(); },
    });
  }

  onMount(() => {
    mountEditor();
  });

  onDestroy(() => {
    editor?.destroy();
    editor = null;
    if (saveFeedbackTimer) clearTimeout(saveFeedbackTimer);
  });

  // Re-mount editor when switching between accounts (accountId change)
  $effect(() => {
    // eslint-disable-next-line @typescript-eslint/no-unused-expressions
    accountId; // subscribe to changes
    if (editor && editorEl) {
      editor.commands.setContent(settingsStore.getAccountSettings(accountId).signature || '');
    }
  });

  function cmd(action: () => void) {
    return (e: MouseEvent) => { e.preventDefault(); action(); };
  }

  function addLink() {
    if (!editor) return;
    const prev = editor.getAttributes('link').href as string | undefined;
    const url  = window.prompt('Enter URL', prev ?? 'https://');
    if (!url) return;
    if (url.trim() === '') editor.chain().focus().unsetLink().run();
    else editor.chain().focus().setLink({ href: url }).run();
  }

  // ── Image paste / drop ──────────────────────────────────────────────────────

  function fileToBase64(file: File): Promise<string> {
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload  = () => resolve(reader.result as string);
      reader.onerror = reject;
      reader.readAsDataURL(file);
    });
  }

  async function insertImageFile(file: File) {
    if (!editor || !file.type.startsWith('image/')) return;
    const src = await fileToBase64(file);
    editor.chain().focus().setImage({ src }).run();
  }

  function onEditorPaste(e: ClipboardEvent) {
    const items = Array.from(e.clipboardData?.items ?? []);
    const imgItem = items.find(i => i.type.startsWith('image/'));
    if (!imgItem) return;
    e.preventDefault();
    imgItem.getAsFile() && insertImageFile(imgItem.getAsFile()!);
  }

  function onEditorDrop(e: DragEvent) {
    const files = Array.from(e.dataTransfer?.files ?? []);
    const img = files.find(f => f.type.startsWith('image/'));
    if (!img) return;
    e.preventDefault();
    insertImageFile(img);
  }

  // ── Clear cache ─────────────────────────────────────────────────────────────
  let clearCacheLoading  = $state(false);
  let clearCacheDone     = $state(false);
  let clearCacheTimer: ReturnType<typeof setTimeout> | null = null;

  async function doClearCache() {
    clearCacheLoading = true;
    try {
      await api.clearMessageCache(accountId);
      clearCacheDone = true;
      if (clearCacheTimer) clearTimeout(clearCacheTimer);
      clearCacheTimer = setTimeout(() => { clearCacheDone = false; clearCacheTimer = null; }, 2500);
    } catch (e) {
      console.error('Failed to clear cache:', e);
    } finally {
      clearCacheLoading = false;
    }
  }

  // ── Re-authentication ───────────────────────────────────────────────────────
  const usesPassword = $derived(account?.config.auth === 'password');
  let reauthLoading = $state(false);
  let reauthDone    = $state(false);
  let reauthError   = $state<string | null>(null);
  let newPassword   = $state('');
  let reauthTimer: ReturnType<typeof setTimeout> | null = null;

  async function doReauthenticate() {
    reauthLoading = true;
    reauthError   = null;
    try {
      if (usesPassword) {
        await api.updatePassword(accountId, newPassword);
        newPassword = '';
      } else {
        await api.reauthorizeMicrosoft(accountId);
      }
      reauthDone = true;
      if (reauthTimer) clearTimeout(reauthTimer);
      reauthTimer = setTimeout(() => { reauthDone = false; reauthTimer = null; }, 4000);
    } catch (e) {
      reauthError = errorMessage(e);
    } finally {
      reauthLoading = false;
    }
  }

  // ── Name, and what the account is used for ─────────────────────────────────
  const KINDS = { outlook: 'Microsoft account', gmail: 'Google account', zoho: 'Zoho account', imap: 'Mail server' } as const;
  let nameDraft = $state('');
  let nameFor = '';
  let optionsSaving = $state(false);
  let optionsError = $state<string | null>(null);

  $effect(() => {
    if (account && nameFor !== account.id) {
      nameFor = account.id;
      nameDraft = account.label ?? '';
      optionsError = null;
    }
  });

  async function saveOptions(change: { label?: string; use_mail?: boolean; use_calendar?: boolean }) {
    if (!account || optionsSaving) return;
    const options = {
      label: (change.label ?? account.label ?? '').trim() || null,
      use_mail: change.use_mail ?? account.use_mail,
      use_calendar: change.use_calendar ?? account.use_calendar,
    };
    optionsSaving = true;
    optionsError = null;
    try {
      const updated = await api.setAccountOptions(account.id, options);
      accountStore.update(updated);
      if (!updated.use_mail) folderStore.forgetAccount(updated.id);
      await calendarStore.reload();
    } catch (e) {
      optionsError = errorMessage(e);
    } finally {
      optionsSaving = false;
    }
  }

  // ── Calendar server (CalDAV) ────────────────────────────────────────────────
  /** Zoho and other password accounts have their calendars over CalDAV. */
  const usesCalDav = $derived(usesPassword && (account?.provider === 'zoho' || account?.provider === 'imap'));
  let calendarUrl = $state('');
  let calendarUrlFor = '';
  let calendarSaving = $state(false);
  let calendarSaved = $state(false);
  let calendarError = $state<string | null>(null);
  const calendarCount = $derived(calendarStore.calendars.filter(c => c.account_id === accountId).length);
  const calendarStatus = $derived(calendarStore.statuses[accountId]);

  $effect(() => {
    if (account && calendarUrlFor !== account.id) {
      calendarUrlFor = account.id;
      calendarUrl = account.config.calendar_url ?? '';
      calendarError = null;
    }
  });

  async function saveCalendarUrl() {
    if (!account) return;
    calendarSaving = true;
    calendarError = null;
    try {
      const value = calendarUrl.trim() || null;
      await api.setCalendarUrl(account.id, value);
      account.config.calendar_url = value;
      calendarSaved = true;
      setTimeout(() => { calendarSaved = false; }, 2500);
    } catch (e) {
      calendarError = errorMessage(e);
    } finally {
      calendarSaving = false;
    }
  }

  // ── Delete account ──────────────────────────────────────────────────────────
  let confirmDelete  = $state(false);
  let deleteLoading  = $state(false);

  async function doDeleteAccount() {
    deleteLoading = true;
    try {
      await api.removeAccount(accountId);
      accountStore.removeAccount(accountId);
      syncStore.removeAccount(accountId);
      folderStore.forgetAccount(accountId);
      uiStore.navigateSettings({ type: 'general', category: 'accounts' });
    } finally {
      deleteLoading = false;
      confirmDelete = false;
    }
  }
</script>

<div class="panel">
  {#if account}
    <div class="acct-heading">
      <AccountIcon {account} size={40} />
      <div>
        <h2 class="panel-title" style="margin-bottom:2px">{accountStore.name(account)}</h2>
        <span class="acct-sub">{account.label ? `${account.email} · ` : ''}{KINDS[account.provider]}</span>
      </div>
    </div>

    <!-- ── Account: name, and what it's used for ───────────────────────────── -->
    <section class="setting-group">
      <h3 class="group-title">Account</h3>
      <div class="setting-row">
        <div class="setting-info">
          <span class="setting-label">Name</span>
          <span class="setting-desc">Shown instead of the address, to tell accounts apart.</span>
        </div>
        <div class="setting-control">
          <input
            class="text-input"
            type="text"
            placeholder={account.email}
            spellcheck="false"
            bind:value={nameDraft}
            onchange={() => saveOptions({ label: nameDraft })}
            onkeydown={(e) => { if (e.key === 'Enter') (e.target as HTMLInputElement).blur(); }}
          />
        </div>
      </div>
      {#if settingsStore.general.accountIcons === 'letters'}
        {@const chosen = acctSettings.iconColor}
        <div class="setting-row">
          <div class="setting-info">
            <span class="setting-label">Icon color</span>
            <span class="setting-desc">The color of the account's letter icon.</span>
          </div>
          <div class="setting-control icon-colors" role="radiogroup" aria-label="Icon color">
            <AccountIcon {account} size={22} />
            <button
              type="button"
              class="icon-swatch icon-swatch-auto"
              role="radio"
              aria-checked={chosen === null}
              class:picked={chosen === null}
              title="Automatic"
              aria-label="Automatic color"
              onclick={() => settingsStore.setAccountSettings(accountId, { iconColor: null })}
            >A</button>
            {#each SOFT_COLORS as color (color)}
              <button
                type="button"
                class="icon-swatch"
                role="radio"
                aria-checked={chosen === color}
                class:picked={chosen === color}
                style:background={color}
                title={color}
                aria-label="Color {color}"
                onclick={() => settingsStore.setAccountSettings(accountId, { iconColor: color })}
              ></button>
            {/each}
            <button
              type="button"
              class="icon-swatch icon-swatch-custom"
              role="radio"
              aria-checked={chosen !== null && !SOFT_COLORS.includes(chosen)}
              class:picked={chosen !== null && !SOFT_COLORS.includes(chosen)}
              style:background={chosen !== null && !SOFT_COLORS.includes(chosen) ? chosen : undefined}
              title="Another color…"
              aria-label="Another color"
              onclick={(e) => {
                const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
                colorPicker.open({
                  x: r.left, y: r.bottom + 4, current: chosen,
                  pick: (color) => settingsStore.setAccountSettings(accountId, { iconColor: color }),
                });
              }}
            ></button>
          </div>
        </div>
      {/if}
      <div class="setting-row">
        <div class="setting-info">
          <span class="setting-label">Use for mail</span>
          <span class="setting-desc">
            {account.provider === 'outlook' && !account.use_mail
              ? 'Signed in for its calendar only: after turning mail on, use Sign in again (below) to give Tokushi mail access.'
              : "Turned off, its mail isn't synced or shown, and what was downloaded is removed from this computer."}
          </span>
        </div>
        <div class="setting-control">
          <label class="settings-toggle">
            <input
              type="checkbox"
              checked={account.use_mail}
              disabled={optionsSaving || (account.use_mail && !account.use_calendar)}
              onchange={(e) => saveOptions({ use_mail: (e.target as HTMLInputElement).checked })}
            />
            <span class="settings-toggle-track"></span>
          </label>
        </div>
      </div>
      <div class="setting-row">
        <div class="setting-info">
          <span class="setting-label">Use for calendar</span>
          <span class="setting-desc">
            {account.provider === 'gmail'
              ? 'Gmail calendars come with Sign in with Google (planned).'
              : "Turned off, its calendars aren't synced or shown."}
          </span>
        </div>
        <div class="setting-control">
          <label class="settings-toggle">
            <input
              type="checkbox"
              checked={account.use_calendar}
              disabled={optionsSaving || (account.use_calendar && !account.use_mail)}
              onchange={(e) => saveOptions({ use_calendar: (e.target as HTMLInputElement).checked })}
            />
            <span class="settings-toggle-track"></span>
          </label>
        </div>
      </div>
      {#if optionsError}<p class="setting-error">{optionsError}</p>{/if}
    </section>

    {#if account.use_mail}
    <!-- ── Signature ───────────────────────────────────────────────────────── -->
    <section class="setting-group">
      <h3 class="group-title">Signature</h3>

      <div class="setting-row sig-mode-row">
        <div class="setting-info">
          <span class="setting-label">Use signature in</span>
          <span class="setting-desc">Choose when to automatically insert your signature.</span>
        </div>
        <div class="setting-control">
          <select
            class="select-input"
            value={acctSettings.signatureMode}
            onchange={(e) => settingsStore.setAccountSettings(accountId, { signatureMode: (e.target as HTMLSelectElement).value as 'new' | 'all' })}
          >
            <option value="new">New emails only</option>
            <option value="all">New emails and replies</option>
          </select>
        </div>
      </div>

      <!-- Signature editor -->
      <div class="sig-editor-wrap">
        <div class="sig-toolbar">
          <button class="tb-btn" class:active={isBold}      onmousedown={cmd(() => editor?.chain().focus().toggleBold().run())}      title="Bold"><strong>B</strong></button>
          <button class="tb-btn" class:active={isItalic}    onmousedown={cmd(() => editor?.chain().focus().toggleItalic().run())}    title="Italic"><em>I</em></button>
          <button class="tb-btn" class:active={isUnderline} onmousedown={cmd(() => editor?.chain().focus().toggleUnderline().run())} title="Underline"><span style="text-decoration:underline">U</span></button>
          <div class="tb-sep"></div>
          <!-- Text color -->
          <button
            bind:this={colorBtnEl}
            class="tb-btn color-btn"
            class:active={!!currentColor}
            style:--color-bar={currentColor ?? 'var(--text-tertiary)'}
            onmousedown={cmd(() => {
              if (editor && !showColorPicker) savedSelection = { from: editor.state.selection.from, to: editor.state.selection.to };
              showColorPicker = !showColorPicker;
            })}
            title="Text color"
          ><span class="color-a">A</span></button>
          <!-- Font family -->
          <select class="sig-font-select" value={currentFont} onmousedown={() => { if (editor) savedSelection = { from: editor.state.selection.from, to: editor.state.selection.to }; }} onchange={applyFont} title="Font family">
            {#each FONTS as f}
              <option value={f.value}>{f.label}</option>
            {/each}
          </select>
          <div class="tb-sep"></div>
          <button class="tb-btn" onmousedown={cmd(addLink)} title="Insert link">
            <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/></svg>
          </button>
          <button class="tb-btn" onmousedown={cmd(async () => {
            const input = document.createElement('input');
            input.type = 'file';
            input.accept = 'image/*';
            input.onchange = async () => { if (input.files?.[0]) await insertImageFile(input.files[0]); };
            input.click();
          })} title="Insert image">
            <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="8.5" cy="8.5" r="1.5"/><polyline points="21 15 16 10 5 21"/></svg>
          </button>
          <span class="tb-hint">Paste or drag images to embed</span>
        </div>
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="sig-editor"
          bind:this={editorEl}
          onpaste={onEditorPaste}
          ondrop={onEditorDrop}
          ondragover={(e) => e.preventDefault()}
        ></div>
      </div>
    </section>

    <!-- ── Sending ───────────────────────────────────────────────────────────── -->
    <section class="setting-group">
      <h3 class="group-title">Sending</h3>

      <div class="setting-row">
        <div class="setting-info">
          <span class="setting-label">Delay sending</span>
          <span class="setting-desc">Sent mail waits this long, with a countdown and Cancel at the bottom of the window, in case you change your mind.</span>
        </div>
        <div class="setting-control">
          <select
            class="select-input"
            value={acctSettings.sendDelay}
            onchange={(e) => settingsStore.setAccountSettings(accountId, { sendDelay: Number((e.target as HTMLSelectElement).value) })}
          >
            {#each SEND_DELAYS as [secs, label] (secs)}
              <option value={secs}>{label}</option>
            {/each}
          </select>
        </div>
      </div>
    </section>

    <!-- ── Sync ──────────────────────────────────────────────────────────────── -->
    <section class="setting-group">
      <h3 class="group-title">Sync</h3>

      <div class="setting-row">
        <div class="setting-info">
          <span class="setting-label">Keep mail on this device</span>
          <span class="setting-desc">Older mail isn't downloaded, and is removed from this device when you shorten the window. It stays on the server.</span>
        </div>
        <div class="setting-control">
          <select
            class="select-input"
            value={syncStore.settings[accountId]?.sync_lookback ?? '3_months'}
            onchange={(e) => syncStore.updateSettings(
              accountId,
              (e.target as HTMLSelectElement).value as SyncLookback,
              syncStore.settings[accountId]?.sync_mode ?? '30_min',
            )}
          >
            <option value="1_month">Last month</option>
            <option value="3_months">Last 3 months</option>
            <option value="6_months">Last 6 months</option>
            <option value="1_year">Last year</option>
            <option value="all">All time</option>
          </select>
        </div>
      </div>

      <div class="setting-row">
        <div class="setting-info">
          <span class="setting-label">Check all folders</span>
          <span class="setting-desc">
            {#if account?.provider === 'outlook'}
              New Inbox mail shows up within a minute (unless this is Never); this sets how often everything else is checked.
            {:else}
              New Inbox mail shows up right away (unless this is Never); this sets how often everything else is checked.
            {/if}
          </span>
        </div>
        <div class="setting-control">
          <select
            class="select-input"
            value={syncStore.settings[accountId]?.sync_mode ?? '30_min'}
            onchange={(e) => syncStore.updateSettings(
              accountId,
              syncStore.settings[accountId]?.sync_lookback ?? '3_months',
              (e.target as HTMLSelectElement).value as SyncMode,
            )}
          >
            <option value="instant">Every 30 seconds</option>
            <option value="10_min">Every 10 minutes</option>
            <option value="30_min">Every 30 minutes</option>
            <option value="1_hour">Hourly</option>
            <option value="1_day">Daily</option>
            <option value="manual">Never (only when I open a folder)</option>
          </select>
        </div>
      </div>
    </section>

    <!-- ── Phishing reports ──────────────────────────────────────────────────── -->
    <section class="setting-group">
      <h3 class="group-title">Phishing reports</h3>

      <div class="setting-row">
        <div class="setting-info">
          <span class="setting-label">Also send reports to</span>
          <span class="setting-desc">
            Report phishing forwards the message here as an attachment, for example to your IT or
            security team.
            {account.provider === 'outlook'
              ? 'Outlook reports it to Microsoft either way.'
              : 'Leave empty to only move it to Junk.'}
          </span>
          {#if reportToError}
            <span class="setting-error">{reportToError}</span>
          {/if}
        </div>
        <div class="setting-control">
          <input
            class="text-input report-to"
            type="email"
            placeholder="security@example.com"
            autocomplete="off"
            spellcheck="false"
            value={acctSettings.phishingReportTo}
            onchange={(e) => saveReportTo((e.target as HTMLInputElement).value)}
          />
        </div>
      </div>
    </section>

    {/if}

    {#if usesCalDav && account.use_calendar}
      <!-- ── Calendar ─────────────────────────────────────────────────────────── -->
      <section class="setting-group">
        <h3 class="group-title">Calendar</h3>
        <div class="setting-row">
          <div class="setting-info">
            <span class="setting-label">Calendar address (CalDAV)</span>
            <span class="setting-desc">
              Leave empty to find it automatically. Otherwise the calendar server's address, or one
              calendar's address per line (for Zoho, each calendar's CalDAV URL from Zoho Calendar's settings).
            </span>
            <textarea
              class="text-input cal-url"
              rows="2"
              placeholder="Found automatically"
              spellcheck="false"
              autocomplete="off"
              bind:value={calendarUrl}
            ></textarea>
            {#if calendarError}
              <span class="setting-error">{calendarError}</span>
            {:else if calendarStatus?.error}
              <span class="setting-error">{calendarStatus.error.message}</span>
            {:else if calendarStatus && !calendarStatus.syncing}
              <span class="setting-desc">
                {calendarCount === 0 ? 'No calendars found.' : `${calendarCount} calendar${calendarCount === 1 ? '' : 's'} found.`}
              </span>
            {/if}
          </div>
          <div class="setting-control">
            <button
              class="action-btn"
              class:done={calendarSaved}
              onclick={saveCalendarUrl}
              disabled={calendarSaving || calendarUrl.trim() === (account.config.calendar_url ?? '')}
            >
              {#if calendarSaving}Saving…{:else if calendarSaved}✓ Saved{:else}Save{/if}
            </button>
          </div>
        </div>
      </section>
    {/if}

    <!-- ── Maintenance ───────────────────────────────────────────────────────── -->
    <section class="setting-group">
      <h3 class="group-title">Maintenance</h3>

      <!-- Re-authenticate -->
      <div class="setting-row">
        <div class="setting-info">
          {#if usesPassword}
            <span class="setting-label">Update password</span>
            <span class="setting-desc">Use this if you changed the password or app password for {account.email}.</span>
            <input
              class="text-input"
              type="password"
              placeholder="New password"
              autocomplete="new-password"
              bind:value={newPassword}
              style="margin-top:6px;max-width:260px"
            />
          {:else}
            <span class="setting-label">Sign in again</span>
            <span class="setting-desc">
              Use this if sync reports a sign-in error, or to grant new permissions
              (such as permission to send mail). Opens a browser tab.
            </span>
          {/if}
          {#if reauthError}
            <span class="setting-error">{reauthError}</span>
          {/if}
        </div>
        <div class="setting-control">
          <button
            class="action-btn"
            class:done={reauthDone}
            onclick={doReauthenticate}
            disabled={reauthLoading || (usesPassword && !newPassword)}
          >
            {#if reauthLoading}
              {usesPassword ? 'Checking…' : 'Waiting…'}
            {:else if reauthDone}
              ✓ Done
            {:else}
              {usesPassword ? 'Save' : 'Sign in'}
            {/if}
          </button>
        </div>
      </div>

      <!-- Clear message cache -->
      {#if account.use_mail}
      <div class="setting-row">
        <div class="setting-info">
          <span class="setting-label">Clear message cache</span>
          <span class="setting-desc">Wipe cached email bodies and previews. Message list stays intact; bodies are re-fetched from the server on next open.</span>
        </div>
        <div class="setting-control">
          <button
            class="action-btn"
            class:done={clearCacheDone}
            onclick={doClearCache}
            disabled={clearCacheLoading}
          >
            {#if clearCacheLoading}
              Clearing…
            {:else if clearCacheDone}
              ✓ Cleared
            {:else}
              Clear cache
            {/if}
          </button>
        </div>
      </div>
      {/if}
    </section>

    <!-- ── Danger zone ─────────────────────────────────────────────────────── -->
    <section class="setting-group danger-zone">
      <h3 class="group-title danger-title">Danger zone</h3>
      <div class="setting-row">
        <div class="setting-info">
          <span class="setting-label">Remove account</span>
          <span class="setting-desc">Permanently remove this account and all its cached data from Tokushi.</span>
        </div>
        <div class="setting-control">
          <button class="danger-btn" onclick={() => confirmDelete = true}>
            Remove account
          </button>
        </div>
      </div>
    </section>
  {:else}
    <p class="not-found">Account not found.</p>
  {/if}
</div>

<!-- ── Color picker popover ─────────────────────────────────────────────────── -->
{#if showColorPicker && colorBtnEl}
  <ColorPicker
    {currentColor}
    anchorEl={colorBtnEl}
    onSelect={applyColor}
    onclose={() => showColorPicker = false}
  />
{/if}

<!-- ── Remove confirmation modal ────────────────────────────────────────────── -->
{#if confirmDelete && account}
  <Modal
    open={true}
    title="Remove account?"
    onclose={() => confirmDelete = false}
  >
    {#snippet body()}
      <p style="margin:0;color:var(--text-secondary)">
        Remove <strong>{account.email}</strong>? All cached messages and drafts for this account will be deleted.
      </p>
    {/snippet}
    {#snippet footer()}
      <button
        class="modal-btn modal-btn-secondary"
        onclick={() => confirmDelete = false}
        disabled={deleteLoading}
      >Cancel</button>
      <button
        class="modal-btn modal-btn-danger"
        onclick={doDeleteAccount}
        disabled={deleteLoading}
      >{deleteLoading ? 'Removing…' : 'Remove'}</button>
    {/snippet}
  </Modal>
{/if}

<style>
  @import './settings-shared.css';

  .text-input {
    background: var(--bg-overlay);
    border: 1px solid var(--border-muted);
    border-radius: 5px;
    color: var(--text-primary);
    font-size: var(--text-sm);
    font-family: var(--font-sans);
    padding: 5px 10px;
    transition: border-color 80ms;
  }
  
  .report-to {
    width: 240px;
  }

  .text-input:focus {
    outline: none;
    border-color: var(--accent-border);
  }


  .acct-heading {
    display: flex;
    align-items: center;
    gap: 14px;
    margin-bottom: 28px;
  }


  .acct-sub {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .sig-mode-row {
    margin-bottom: 12px;
  }

  /* Signature editor */
  .sig-editor-wrap {
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    overflow: hidden;
    background: var(--bg-inset);
    margin-top: 4px;
  }

  .sig-toolbar {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 4px 6px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-elevated);
  }

  .tb-sep {
    width: 1px;
    height: 14px;
    background: var(--border-subtle);
    margin: 0 3px;
  }

  .tb-hint {
    margin-left: auto;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    opacity: 0.7;
    pointer-events: none;
  }

  :global(.sig-toolbar .tb-btn) {
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 3px 7px;
    border: 1px solid transparent;
    border-radius: 4px;
    background: transparent;
    color: var(--text-secondary);
    font-size: var(--text-xs);
    cursor: pointer;
    line-height: 1;
    min-width: 24px;
    transition: background 80ms, color 80ms, border-color 80ms;
  }

  :global(.sig-toolbar .tb-btn:hover) {
    background: var(--bg-overlay);
    color: var(--text-primary);
    border-color: var(--border-subtle);
  }

  :global(.sig-toolbar .tb-btn.active) {
    background: var(--accent-dim);
    color: var(--accent);
    border-color: var(--accent-border);
  }

  /* Color button in sig toolbar */
  :global(.sig-toolbar .color-btn) {
    padding-bottom: 2px;
    flex-direction: column;
    gap: 1px;
  }

  .color-a {
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    line-height: 1;
  }

  :global(.sig-toolbar .color-btn)::after {
    content: '';
    display: block;
    width: 12px;
    height: 2px;
    background: var(--color-bar, var(--text-tertiary));
    border-radius: 1px;
    transition: background 80ms;
  }

  /* Font select in sig toolbar */
  .sig-font-select {
    background: transparent;
    border: 1px solid transparent;
    border-radius: 4px;
    color: var(--text-secondary);
    font-size: var(--text-xs);
    font-family: var(--font-sans);
    cursor: pointer;
    padding: 3px 4px;
    max-width: 118px;
    height: 24px;
    transition: border-color 80ms, background 80ms, color 80ms;
    appearance: none;
    -webkit-appearance: none;
    background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='8' height='8' viewBox='0 0 24 24' fill='none' stroke='%235e5a57' stroke-width='2.5'%3E%3Cpath d='M6 9l6 6 6-6'/%3E%3C/svg%3E");
    background-repeat: no-repeat;
    background-position: right 4px center;
    padding-right: 18px;
  }

  .sig-font-select:hover {
    border-color: var(--border-subtle);
    background-color: var(--bg-overlay);
    color: var(--text-primary);
  }

  .sig-font-select:focus {
    outline: none;
    border-color: var(--border-subtle);
  }

  .sig-editor {
    min-height: 140px;
    max-height: 300px;
    overflow-y: auto;
    padding: 10px 14px;
    color: var(--text-primary);
    font-size: var(--text-sm);
    line-height: var(--leading-relaxed);
    caret-color: var(--accent);
  }

  :global(.sig-editor .ProseMirror) {
    outline: none;
    min-height: 80px;
  }

  :global(.sig-editor .ProseMirror p.is-editor-empty:first-child::before) {
    content: attr(data-placeholder);
    float: left;
    color: var(--text-tertiary);
    pointer-events: none;
    height: 0;
  }

  :global(.sig-editor .ProseMirror a)  { color: var(--accent); text-decoration: underline; }
  :global(.sig-editor .ProseMirror img) { max-width: 100%; height: auto; border-radius: 3px; }

  /* Danger zone */
  .danger-zone {
    border-top: 1px solid rgba(212, 97, 78, 0.2);
    padding-top: 8px;
    margin-top: 8px;
  }

  .danger-title { color: var(--color-error) !important; }

  .action-btn {
    padding: 6px 14px;
    border-radius: 5px;
    background: var(--bg-overlay);
    border: 1px solid var(--border-muted);
    color: var(--text-secondary);
    font-size: var(--text-sm);
    font-family: var(--font-sans);
    cursor: pointer;
    transition: background 80ms, color 80ms, border-color 80ms;
    white-space: nowrap;
    min-width: 96px;
  }

  .action-btn:hover:not(:disabled) {
    background: var(--bg-elevated);
    color: var(--text-primary);
    border-color: var(--border-subtle);
  }

  .action-btn:disabled {
    opacity: 0.6;
    cursor: default;
  }

  .action-btn.done {
    color: var(--color-success);
    border-color: rgba(106, 168, 118, 0.4);
    background: rgba(106, 168, 118, 0.08);
  }

  .danger-btn {
    padding: 6px 14px;
    border-radius: 5px;
    background: rgba(212, 97, 78, 0.1);
    border: 1px solid rgba(212, 97, 78, 0.35);
    color: var(--color-error);
    font-size: var(--text-sm);
    font-family: var(--font-sans);
    cursor: pointer;
    transition: background 80ms, color 80ms;
    white-space: nowrap;
  }

  .danger-btn:hover {
    background: var(--color-error);
    color: #fff;
    border-color: var(--color-error);
  }

  .setting-error {
    display: block;
    margin-top: 5px;
    font-size: var(--text-xs);
    color: var(--color-error);
    line-height: var(--leading-snug);
  }

  .not-found {
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    padding: 32px 40px;
  }
  .cal-url {
    margin-top: 6px;
    width: 100%;
    max-width: 420px;
    min-height: 44px;
    resize: vertical;
    font-family: var(--font-mono, monospace);
    font-size: 12px;
  }

  .icon-colors {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 5px;
    max-width: 280px;
  }

  .icon-colors > :global(:first-child) { margin-right: 6px; }

  .icon-swatch {
    width: 18px;
    height: 18px;
    padding: 0;
    border: 1px solid var(--border-muted);
    border-radius: 50%;
    cursor: pointer;
  }

  .icon-swatch.picked {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .icon-swatch-auto {
    background: var(--bg-overlay);
    color: var(--text-secondary);
    font-size: 9px;
    font-weight: var(--weight-semibold);
  }

  .icon-swatch-custom {
    background: conic-gradient(#e06c6c, #e0c36c, #6ce08a, #6cc6e0, #8a6ce0, #e06cc3, #e06c6c);
  }
</style>

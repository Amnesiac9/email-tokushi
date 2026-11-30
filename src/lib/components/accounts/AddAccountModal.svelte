<script lang="ts">
  import Modal from '$lib/components/ui/Modal.svelte';
  import ProviderIcon from '$lib/components/ui/ProviderIcon.svelte';
  import {
    api,
    errorMessage,
    isErrorKind,
    type Account,
    type AccountPreset,
    type Endpoint,
    type ProviderKind,
    type Security,
    type SyncLookback,
  } from '$lib/api';

  let { open, onclose, onadded }: {
    open:    boolean;
    onclose: () => void;
    onadded: (account: Account) => void;
  } = $props();

  const LOOKBACK_OPTIONS: { value: SyncLookback; label: string }[] = [
    { value: '1_month',  label: 'Last month' },
    { value: '3_months', label: 'Last 3 months' },
    { value: '6_months', label: 'Last 6 months' },
    { value: '1_year',   label: 'Last year' },
    { value: 'all',      label: 'All mail' },
  ];


  let presets  = $state<AccountPreset[]>([]);
  let preset   = $state<AccountPreset | null>(null);
  let busy     = $state(false);
  let error    = $state<string | null>(null);

  // Form fields
  let displayName  = $state('');
  let email        = $state('');
  let password     = $state('');
  let lookback     = $state<SyncLookback>('3_months');
  let showAdvanced = $state(false);
  let username     = $state('');
  let imap         = $state<Endpoint>({ host: '', port: 993, security: 'tls' });
  let smtp         = $state<Endpoint>({ host: '', port: 465, security: 'tls' });
  let useMail      = $state(true);
  let useCalendar  = $state(true);

  $effect(() => {
    if (open && presets.length === 0) {
      api.accountPresets().then(p => (presets = p)).catch(e => (error = errorMessage(e)));
    }
  });

  function reset() {
    preset = null;
    busy = false;
    error = null;
    displayName = email = password = username = '';
    lookback = '3_months';
    showAdvanced = false;
    useMail = useCalendar = true;
  }

  function close() {
    if (busy && preset?.config.auth === 'password') return;
    reset();
    onclose();
  }

  function choose(p: AccountPreset) {
    preset = p;
    error = null;
    imap = { ...p.config.imap };
    smtp = { ...p.config.smtp };
    // Gmail's calendars need Sign in with Google (not yet).
    useMail = true;
    useCalendar = p.provider !== 'gmail';
    showAdvanced = p.provider === 'imap';
  }

  /** For manual setup, guess imap./smtp. hosts from the email domain. */
  function guessHosts() {
    if (preset?.provider !== 'imap') return;
    const domain = email.split('@')[1]?.trim();
    if (!domain) return;
    if (!imap.host) imap.host = `imap.${domain}`;
    if (!smtp.host) smtp.host = `smtp.${domain}`;
  }

  /** Switch to the conventional port when the security mode changes. */
  function onSecurityChange(ep: Endpoint, security: Security, kind: 'imap' | 'smtp') {
    const defaults = kind === 'imap' ? { tls: 993, start_tls: 143 } : { tls: 465, start_tls: 587 };
    if (Object.values(defaults).includes(ep.port)) ep.port = defaults[security];
    ep.security = security;
  }

  async function signInWithMicrosoft() {
    busy = true;
    error = null;
    try {
      const account = await api.addMicrosoftAccount(lookback, useMail, useCalendar);
      reset();
      onadded(account);
    } catch (e) {
      error = errorMessage(e);
    } finally {
      busy = false;
    }
  }

  async function addPasswordAccount() {
    if (!preset) return;
    busy = true;
    error = null;
    try {
      const account = await api.addPasswordAccount({
        provider:      preset.provider,
        display_name:  displayName.trim(),
        email:         email.trim(),
        password,
        config:        { imap, smtp, username: username.trim(), auth: 'password' },
        sync_lookback: lookback,
        use_mail:      useMail,
        use_calendar:  useCalendar,
      });
      reset();
      onadded(account);
    } catch (e) {
      error = isErrorKind(e, 'auth')
        ? `${errorMessage(e)}\nCheck the password${preset.help ? ' (see the note above)' : ''}.`
        : errorMessage(e);
    } finally {
      busy = false;
    }
  }

  const canSubmit = $derived(
    !!preset && email.includes('@') && password.length > 0 && !!imap.host.trim() && !!smtp.host.trim() && !busy
      && (useMail || useCalendar)
  );
</script>

{#snippet useFor(disabled: boolean)}
  <fieldset class="use-for">
    <legend>Use for</legend>
    <label class="check"><input type="checkbox" bind:checked={useMail} {disabled} /> Mail</label>
    <label class="check">
      <input type="checkbox" bind:checked={useCalendar} disabled={disabled || preset?.provider === 'gmail'} /> Calendar
    </label>
    {#if !useMail && !useCalendar}<small class="help">Choose mail, calendar, or both.</small>{/if}
    {#if !useMail}<small class="help">Its mail won't be downloaded; only its calendars show.</small>{/if}
  </fieldset>
{/snippet}

<Modal {open} title={preset ? `Add ${preset.label}` : 'Add account'} onclose={close}>
  {#snippet body()}
    {#if !preset}
      <div class="provider-grid">
        {#each presets as p (p.provider)}
          <button class="provider-card" type="button" onclick={() => choose(p)}>
            <ProviderIcon provider={p.provider} size={28} />
            <span class="provider-label">{p.label}</span>
          </button>
        {/each}
      </div>
      {#if error}<p class="form-error">{error}</p>{/if}

    {:else if preset.config.auth === 'microsoft'}
      <p class="lead">You'll sign in with Microsoft in your browser, then come back here.</p>
      {@render useFor(busy)}
      {#if useMail}
        <label class="field">
          <span>Keep mail on this device from</span>
          <select class="input" bind:value={lookback} disabled={busy}>
            {#each LOOKBACK_OPTIONS as o (o.value)}<option value={o.value}>{o.label}</option>{/each}
          </select>
        </label>
      {/if}
      {#if busy}
        <p class="waiting">Waiting for you to finish signing in in the browser…</p>
      {/if}
      {#if error}<p class="form-error">{error}</p>{/if}

    {:else}
      <form class="form" onsubmit={(e) => { e.preventDefault(); if (canSubmit) addPasswordAccount(); }}>
        <label class="field">
          <span>Your name</span>
          <input class="input" bind:value={displayName} placeholder="Shown to people you email" autocomplete="name" />
        </label>
        <label class="field">
          <span>Email address</span>
          <input class="input" type="email" bind:value={email} onblur={guessHosts} placeholder="you@example.com" autocomplete="email" required />
        </label>
        <label class="field">
          <span>{preset.provider === 'imap' ? 'Password' : 'App password'}</span>
          <input class="input" type="password" bind:value={password} autocomplete="current-password" required />
          {#if preset.help}
            <small class="help">
              {preset.help}
              {#if preset.help_url}
                {@const url = preset.help_url}
                <button type="button" class="help-link" onclick={() => api.openLink(url)}>Create an app password ↗</button>
              {/if}
            </small>
          {/if}
        </label>
        {@render useFor(false)}
        {#if useMail}
          <label class="field">
            <span>Keep mail on this device from</span>
            <select class="input" bind:value={lookback}>
              {#each LOOKBACK_OPTIONS as o (o.value)}<option value={o.value}>{o.label}</option>{/each}
            </select>
          </label>
        {/if}

        <button type="button" class="advanced-toggle" onclick={() => (showAdvanced = !showAdvanced)} aria-expanded={showAdvanced}>
          {showAdvanced ? '▾' : '▸'} Advanced: server settings
        </button>

        {#if showAdvanced}
          <div class="advanced">
            {#each [{ label: 'Incoming (IMAP)', ep: imap, kind: 'imap' as const }, { label: 'Outgoing (SMTP)', ep: smtp, kind: 'smtp' as const }] as row (row.kind)}
              <fieldset class="server-row">
                <legend>{row.label}</legend>
                <input class="input host" bind:value={row.ep.host} placeholder="server.example.com" aria-label="{row.label} server" />
                <input class="input port" type="number" min="1" max="65535" bind:value={row.ep.port} aria-label="{row.label} port" />
                <select
                  class="input sec"
                  value={row.ep.security}
                  onchange={(e) => onSecurityChange(row.ep, (e.target as HTMLSelectElement).value as Security, row.kind)}
                  aria-label="{row.label} security"
                >
                  <option value="tls">SSL/TLS</option>
                  <option value="start_tls">STARTTLS</option>
                </select>
              </fieldset>
            {/each}
            <label class="field">
              <span>Username</span>
              <input class="input" bind:value={username} placeholder="Same as email address" autocomplete="username" />
            </label>
          </div>
        {/if}

        {#if error}<p class="form-error">{error}</p>{/if}
        <button type="submit" hidden tabindex="-1" aria-label="Add account"></button>
      </form>
    {/if}
  {/snippet}

  {#snippet footer()}
    {#if preset}
      <button class="btn" type="button" onclick={() => { preset = null; error = null; }} disabled={busy && preset.config.auth === 'password'}>Back</button>
      {#if preset.config.auth === 'microsoft'}
        <button class="btn primary" type="button" onclick={signInWithMicrosoft} disabled={busy || (!useMail && !useCalendar)}>
          {busy ? 'Signing in…' : 'Sign in with Microsoft'}
        </button>
      {:else}
        <button class="btn primary" type="button" onclick={addPasswordAccount} disabled={!canSubmit}>
          {busy ? 'Checking connection…' : 'Add account'}
        </button>
      {/if}
    {:else}
      <button class="btn" type="button" onclick={close}>Cancel</button>
    {/if}
  {/snippet}
</Modal>

<style>
  .provider-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
  }

  .provider-card {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 14px 12px;
    border: 1px solid var(--border-muted);
    border-radius: 8px;
    background: var(--bg-inset);
    color: var(--text-primary);
    font: inherit;
    font-size: var(--text-sm);
    text-align: left;
    cursor: pointer;
    transition: border-color 80ms, background 80ms;
  }

  .provider-card:hover,
  .provider-card:focus-visible {
    border-color: var(--accent-border);
    background: var(--accent-dim);
    outline: none;
  }

  .use-for {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 16px;
    margin: 0 0 12px;
    padding: 0;
    border: none;
  }

  .use-for legend {
    float: left;
    margin-right: 6px;
    padding: 0;
    color: var(--text-secondary);
    font-size: var(--text-sm);
  }

  .use-for .help {
    flex-basis: 100%;
  }

  .check {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: var(--text-sm);
    color: var(--text-primary);
    cursor: pointer;
  }
  .provider-label { font-weight: var(--weight-medium, 500); }

  .lead { margin: 0 0 12px; }

  .form { display: flex; flex-direction: column; gap: 10px; }

  .field { display: flex; flex-direction: column; gap: 4px; }
  .field > span { font-size: var(--text-xs); color: var(--text-secondary); }

  .input {
    background: var(--bg-inset);
    border: 1px solid var(--border-muted);
    border-radius: 5px;
    color: var(--text-primary);
    font: inherit;
    font-size: var(--text-sm);
    padding: 6px 9px;
    min-width: 0;
  }

  .input:focus { outline: none; border-color: var(--accent-border); }

  .help { color: var(--text-tertiary); font-size: var(--text-xs); line-height: 1.4; }
  .help-link {
    border: none;
    background: none;
    padding: 0;
    color: var(--accent);
    font: inherit;
    cursor: pointer;
    text-decoration: underline;
  }
  .help-link:hover { color: var(--accent-hover); }

  .advanced-toggle {
    align-self: flex-start;
    background: none;
    border: none;
    padding: 0;
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--text-xs);
    cursor: pointer;
  }

  .advanced-toggle:hover { color: var(--text-primary); }

  .advanced {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 10px;
    border: 1px solid var(--border-subtle);
    border-radius: 6px;
  }

  .server-row {
    display: grid;
    grid-template-columns: 1fr 72px 100px;
    gap: 6px;
    border: none;
    margin: 0;
    padding: 0;
  }

  .server-row legend {
    padding: 0 0 4px;
    font-size: var(--text-xs);
    color: var(--text-secondary);
  }

  .waiting { margin: 12px 0 0; color: var(--text-secondary); }

  .form-error {
    margin: 10px 0 0;
    color: var(--color-error);
    font-size: var(--text-xs);
    white-space: pre-line;
    word-break: break-word;
  }

  .btn {
    padding: 6px 14px;
    border-radius: 6px;
    border: 1px solid var(--border-muted);
    background: transparent;
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--text-sm);
    cursor: pointer;
  }

  .btn:hover:not(:disabled) { color: var(--text-primary); background: var(--bg-inset); }
  .btn:disabled { opacity: 0.5; cursor: default; }

  .btn.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent);
    font-weight: var(--weight-semibold, 600);
  }

  .btn.primary:hover:not(:disabled) { background: var(--accent-hover); color: var(--on-accent); }
</style>

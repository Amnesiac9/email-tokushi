<script lang="ts">
  // New calendar, rename, or delete (with its events).
  import Modal from '../ui/Modal.svelte';
  import { api, errorMessage } from '$lib/api';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { calendarStore } from '$lib/stores/calendar.svelte';

  const dialog = $derived(calendarStore.dialog!);
  let name = $state(calendarStore.dialog?.kind === 'rename' ? calendarStore.dialog.calendar?.name ?? '' : '');
  let busy = $state(false);
  let error = $state<string | null>(null);

  const account = $derived(accountStore.accounts.find(a => a.id === dialog.accountId));
  const title = $derived(
    dialog.kind === 'new' ? 'New calendar' : dialog.kind === 'rename' ? 'Rename calendar' : 'Delete calendar',
  );

  async function submit() {
    if (busy) return;
    busy = true;
    error = null;
    try {
      if (dialog.kind === 'new') await api.createCalendar(dialog.accountId, name);
      else if (dialog.kind === 'rename') await api.renameCalendar(dialog.accountId, dialog.calendar!.id, name);
      else await api.deleteCalendar(dialog.accountId, dialog.calendar!.id);
      calendarStore.dialog = null;
      await calendarStore.reload();
    } catch (e) {
      error = errorMessage(e);
    } finally {
      busy = false;
    }
  }
</script>

<Modal open {title} onclose={() => (calendarStore.dialog = null)}>
  {#snippet body()}
    {#if dialog.kind === 'delete'}
      <p class="cd-text">
        Delete <strong>{dialog.calendar?.name}</strong> and all of its events from {accountStore.name(account)}? This can't be undone.
      </p>
    {:else}
      <form onsubmit={(e) => { e.preventDefault(); submit(); }}>
        <label class="cd-label" for="calendar-name">Name</label>
        <!-- svelte-ignore a11y_autofocus -->
        <input id="calendar-name" class="cd-input" bind:value={name} autofocus placeholder="Calendar name" />
        {#if dialog.kind === 'new'}<p class="cd-hint">In {accountStore.name(account)}</p>{/if}
      </form>
    {/if}
    {#if error}<p class="cd-error" role="alert">{error}</p>{/if}
  {/snippet}
  {#snippet footer()}
    <button class="cd-btn" onclick={() => (calendarStore.dialog = null)}>Cancel</button>
    <button
      class="cd-btn"
      class:primary={dialog.kind !== 'delete'}
      class:danger={dialog.kind === 'delete'}
      disabled={busy || (dialog.kind !== 'delete' && !name.trim())}
      onclick={submit}
    >
      {busy ? 'Working…' : dialog.kind === 'new' ? 'Create' : dialog.kind === 'rename' ? 'Rename' : 'Delete'}
    </button>
  {/snippet}
</Modal>

<style>
  .cd-text {
    margin: 0;
    font-size: calc(13px * var(--text-scale));
    line-height: 1.5;
  }

  .cd-label {
    display: block;
    margin-bottom: 6px;
    font-size: calc(12px * var(--text-scale));
    color: var(--text-secondary);
  }

  .cd-input {
    width: 100%;
    height: 32px;
    padding: 0 10px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: calc(13px * var(--text-scale));
  }

  .cd-hint {
    margin: 6px 0 0;
    font-size: calc(12px * var(--text-scale));
    color: var(--text-tertiary);
  }

  .cd-error {
    margin: 10px 0 0;
    font-size: calc(12.5px * var(--text-scale));
    color: var(--color-error);
  }

  .cd-btn {
    height: 30px;
    padding: 0 14px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: calc(13px * var(--text-scale));
    cursor: pointer;
  }

  .cd-btn.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
  }

  .cd-btn.danger {
    background: var(--color-error);
    border-color: var(--color-error);
    color: #fff;
    font-weight: 600;
  }

  .cd-btn:disabled {
    opacity: 0.6;
    cursor: default;
  }
</style>

<script lang="ts">
  // Due reminders in the corner (Mail and Calendar): join, open, snooze, dismiss.
  import Icon from '../ui/Icon.svelte';
  import { reminderStore } from '$lib/stores/reminders.svelte';
  import { eventStart } from '$lib/calendar/dates';
  import { calendarStore } from '$lib/stores/calendar.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
  import { openEmailLink } from '$lib/links';
  import type { ReminderNotice } from '$lib/api';

  // Update relative times every 30 seconds, or sooner when a card expires.
  $effect(() => {
    if (!reminderStore.active.length) return;
    const next = Math.min(reminderStore.now + 30_000, ...reminderStore.active.map(r => r.expiresAt));
    const timer = setTimeout(() => reminderStore.refresh(), Math.max(0, next - Date.now()));
    return () => clearTimeout(timer);
  });

  const SNOOZE = [5, 10, 15, 30, 60];

  function when(r: ReminderNotice): string {
    if (r.all_day) return 'All day';
    const minutes = Math.round((eventStart(r).getTime() - reminderStore.now) / 60_000);
    if (minutes > 0) return minutes < 60 ? `In ${minutes} min` : `In ${Math.round(minutes / 60)} h`;
    if (minutes === 0) return 'Now';
    return -minutes < 60 ? `Started ${-minutes} min ago` : `Started ${Math.round(-minutes / 60)} h ago`;
  }

  function open(r: ReminderNotice) {
    uiStore.setMode('calendar');
    calendarStore.opened();
    calendarStore.goTo(eventStart(r));
  }
</script>

<svelte:window onfocus={() => reminderStore.refresh()} />
<svelte:document onvisibilitychange={() => reminderStore.refresh()} />

{#if reminderStore.active.length || reminderStore.error}
  <div class="reminders" role="region" aria-label="Reminders">
    {#if reminderStore.error}
      <div class="rem-error" role="alert">
        <span>{reminderStore.error}</span>
        <button aria-label="Dismiss" onclick={() => (reminderStore.error = null)}>×</button>
      </div>
    {/if}
    {#each reminderStore.active as r (r.event_id)}
      <div class="rem">
        <div class="rem-head">
          <Icon name="bell" size={13} />
          <button class="rem-title" title="Show in the calendar" onclick={() => open(r)}>{r.title || '(No title)'}</button>
          <button class="rem-x" aria-label="Dismiss" title="Dismiss" onclick={() => reminderStore.dismiss(r)}><Icon name="close" size={12} /></button>
        </div>
        <div class="rem-when">{when(r)}{r.location ? ` · ${r.location}` : ''}</div>
        <div class="rem-actions">
          {#if r.online_url}
            <button class="rem-btn primary" onclick={() => openEmailLink(r.online_url!, r.account_id, 'Join')}><Icon name="video" size={12} /> Join</button>
          {/if}
          <select
            class="rem-snooze"
            aria-label="Snooze"
            value=""
            onchange={(e) => { const v = Number((e.target as HTMLSelectElement).value); if (v) reminderStore.snooze(r, v); }}
          >
            <option value="">Snooze…</option>
            {#each SNOOZE as m (m)}
              <option value={m}>{m < 60 ? `${m} minutes` : '1 hour'}</option>
            {/each}
          </select>
          <button class="rem-btn" onclick={() => reminderStore.dismiss(r)}>Dismiss</button>
        </div>
      </div>
    {/each}
    {#if reminderStore.active.length > 1}
      <button class="rem-all" onclick={() => reminderStore.dismissAll()}>Dismiss all</button>
    {/if}
  </div>
{/if}

<style>
  .reminders {
    position: fixed;
    right: 16px;
    bottom: 16px;
    z-index: 450;
    width: 300px;
    max-height: calc(100vh - 32px);
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .rem,
  .rem-error {
    padding: 10px 12px;
    border: 1px solid var(--border-muted);
    border-radius: 10px;
    background: var(--bg-elevated);
    box-shadow: var(--shadow-md);
    font-size: 12.5px;
    color: var(--text-primary);
  }

  .rem-error {
    display: flex;
    gap: 8px;
    border-color: color-mix(in srgb, var(--color-error) 50%, transparent);
  }

  .rem-error span {
    flex: 1;
  }

  .rem-error button {
    border: none;
    background: none;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .rem-head {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--accent);
  }

  .rem-title {
    flex: 1;
    min-width: 0;
    padding: 0;
    border: none;
    background: none;
    color: var(--text-primary);
    font: inherit;
    font-weight: 600;
    text-align: left;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    cursor: pointer;
  }

  .rem-title:hover {
    text-decoration: underline;
  }

  .rem-x {
    display: flex;
    padding: 2px;
    border: none;
    border-radius: 4px;
    background: none;
    color: var(--text-tertiary);
    cursor: pointer;
  }

  .rem-x:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .rem-when {
    margin: 2px 0 8px 21px;
    color: var(--text-secondary);
  }

  .rem-actions {
    display: flex;
    gap: 6px;
    margin-left: 21px;
  }

  .rem-btn,
  .rem-snooze {
    height: 26px;
    padding: 0 10px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: 12px;
    cursor: pointer;
  }

  .rem-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }

  .rem-btn.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
  }

  .rem-snooze {
    padding: 0 4px;
  }

  .rem-all {
    align-self: flex-end;
    padding: 4px 10px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-elevated);
    color: var(--text-secondary);
    font: inherit;
    font-size: 12px;
    cursor: pointer;
  }
</style>

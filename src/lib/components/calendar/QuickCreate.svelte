<script lang="ts">
  // The small card for a new event at a clicked time: title, calendar, Save.
  import { settingsStore } from '$lib/stores/settings.svelte';
  import Icon from '../ui/Icon.svelte';
  import { eventEditor, draftRange } from '$lib/stores/eventEditor.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { addDays, formatTime, sameDay } from '$lib/calendar/dates';

  // Wider with larger text (Appearance → Text size).
  const WIDTH = $derived(Math.round(320 * settingsStore.general.textScale));
  const quick = $derived(eventEditor.quick!);
  const draft = $derived(quick.draft);

  let card = $state<HTMLDivElement | null>(null);
  let pos = $state({ left: -9999, top: 0 });

  $effect(() => {
    const { x, y } = quick;
    if (!card) return;
    const height = card.offsetHeight;
    let left = x + 12;
    if (left + WIDTH > window.innerWidth - 8) left = x - 12 - WIDTH;
    pos = { left: Math.max(8, left), top: Math.max(8, Math.min(y - 24, window.innerHeight - height - 8)) };
  });

  const when = $derived.by(() => {
    const { start, end } = draftRange(draft);
    const day = (d: Date) => d.toLocaleDateString([], { weekday: 'short', month: 'short', day: 'numeric' });
    if (draft.allDay) {
      const last = addDays(end, -1);
      return sameDay(start, last) ? `${day(start)} · All day` : `${day(start)} – ${day(last)}`;
    }
    return `${day(start)} · ${formatTime(start)} – ${formatTime(end)}`;
  });

  const groups = $derived(
    accountStore.accounts
      .map(a => ({ account: a, calendars: eventEditor.writable().filter(c => c.account_id === a.id) }))
      .filter(g => g.calendars.length > 0),
  );

  function onWindowPointerDown(e: PointerEvent) {
    if (card && !card.contains(e.target as Node)) eventEditor.closeQuick();
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation();
      eventEditor.closeQuick();
    } else if (e.key === 'Enter' && (e.target as HTMLElement).tagName === 'INPUT') {
      e.preventDefault();
      eventEditor.save('quick');
    }
  }
</script>

<svelte:window onpointerdown={onWindowPointerDown} />

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="quick"
  bind:this={card}
  role="dialog"
  aria-label="New event"
  tabindex="-1"
  style:left="{pos.left}px"
  style:top="{pos.top}px"
  style:width="{WIDTH}px"
  onkeydown={onKeydown}
>
  <!-- svelte-ignore a11y_autofocus -->
  <input class="q-title" placeholder="Add a title" aria-label="Title" bind:value={draft.title} autofocus />
  <div class="q-row"><Icon name="clock" size={13} /> <span>{when}</span></div>
  <div class="q-row">
    <Icon name="calendar" size={13} />
    <select
      aria-label="Calendar"
      value={`${draft.accountId}/${draft.calendarId}`}
      onchange={(e) => {
        const [accountId, ...rest] = (e.target as HTMLSelectElement).value.split('/');
        draft.accountId = accountId;
        draft.calendarId = rest.join('/');
      }}
    >
      {#each groups as g (g.account.id)}
        <optgroup label={accountStore.name(g.account)}>
          {#each g.calendars as c (c.id)}
            <option value={`${c.account_id}/${c.id}`}>{c.name}</option>
          {/each}
        </optgroup>
      {/each}
    </select>
  </div>
  {#if quick.error}<p class="q-error" role="alert">{quick.error}</p>{/if}
  <div class="q-actions">
    <button class="q-btn" onclick={() => eventEditor.expandQuick()}>More options</button>
    <button class="q-btn primary" disabled={quick.saving} onclick={() => eventEditor.save('quick')}>
      {quick.saving ? 'Saving…' : 'Save'}
    </button>
  </div>
</div>

<style>
  .quick {
    position: fixed;
    z-index: 60;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 14px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-muted);
    border-radius: 10px;
    box-shadow: var(--shadow-md);
    font-size: calc(12.5px * var(--text-scale));
    color: var(--text-primary);
    outline: none;
  }

  .q-title {
    border: none;
    border-bottom: 2px solid var(--border-muted);
    background: transparent;
    padding: 4px 2px;
    font: inherit;
    font-size: calc(15px * var(--text-scale));
    font-weight: 600;
    color: var(--text-primary);
    outline: none;
  }

  .q-title:focus {
    border-bottom-color: var(--accent);
  }

  .q-row {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text-secondary);
  }

  select {
    flex: 1;
    min-width: 0;
    height: 28px;
    padding: 0 6px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
  }

  .q-error {
    margin: 0;
    color: var(--color-error);
  }

  .q-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }

  .q-btn {
    height: 28px;
    padding: 0 12px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    cursor: pointer;
  }

  .q-btn:hover:not(:disabled) {
    background: var(--bg-overlay);
  }

  .q-btn.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
  }

  .q-btn:disabled {
    opacity: 0.6;
  }
</style>

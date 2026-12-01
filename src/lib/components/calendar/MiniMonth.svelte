<script lang="ts">
  // Month at a glance in the sidebar: pick a day to show it.
  import Icon from '../ui/Icon.svelte';
  import { clock } from '$lib/stores/clock.svelte';
  import { addMonths, dayKey, firstDayOfWeek, sameDay, viewDays } from '$lib/calendar/dates';

  let { selected, shown, onpick }: {
    /** The selected date. */
    selected: Date;
    /** Days the main view shows (highlighted). */
    shown:    Date[];
    onpick:   (date: Date) => void;
  } = $props();

  /** First of the month on display: the selection's, until stepped through. */
  let month = $derived(new Date(selected.getFullYear(), selected.getMonth(), 1));

  const days = $derived(viewDays('month', month));
  const shownKeys = $derived(new Set(shown.map(dayKey)));
  const weekdays = $derived(
    Array.from({ length: 7 }, (_, i) => {
      // 2023-01-01 was a Sunday.
      const d = new Date(2023, 0, 1 + ((firstDayOfWeek() + i) % 7));
      return { short: d.toLocaleDateString([], { weekday: 'narrow' }), long: d.toLocaleDateString([], { weekday: 'long' }) };
    }),
  );
  const title = $derived(month.toLocaleDateString([], { month: 'long', year: 'numeric' }));
</script>

<div class="mini-month">
  <div class="mm-head">
    <span class="mm-title">{title}</span>
    <button class="mm-step" aria-label="Previous month" onclick={() => (month = addMonths(month, -1))}>
      <Icon name="chevronLeft" size={14} />
    </button>
    <button class="mm-step" aria-label="Next month" onclick={() => (month = addMonths(month, 1))}>
      <Icon name="chevronRight" size={14} />
    </button>
  </div>
  <div class="mm-grid" role="grid" aria-label={title}>
    {#each weekdays as w (w.long)}
      <span class="mm-weekday" title={w.long} role="columnheader">{w.short}</span>
    {/each}
    {#each days as d (dayKey(d))}
      <button
        class="mm-day"
        class:other={d.getMonth() !== month.getMonth()}
        class:today={sameDay(d, clock.today)}
        class:selected={sameDay(d, selected)}
        class:in-view={shownKeys.has(dayKey(d))}
        aria-label={d.toLocaleDateString([], { weekday: 'long', month: 'long', day: 'numeric', year: 'numeric' })}
        onclick={() => onpick(d)}
      >{d.getDate()}</button>
    {/each}
  </div>
</div>

<style>
  .mini-month {
    padding: 4px 10px 8px;
  }

  .mm-head {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 0 2px 4px 4px;
  }

  .mm-title {
    flex: 1;
    font-size: calc(12.5px * var(--text-scale));
    font-weight: 600;
    color: var(--text-primary);
  }

  .mm-step {
    width: 24px;
    height: 24px;
    display: flex;
    align-items: center;
    justify-content: center;
    border: none;
    border-radius: 5px;
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .mm-step:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .mm-grid {
    display: grid;
    grid-template-columns: repeat(7, 1fr);
    row-gap: 1px;
  }

  .mm-weekday {
    text-align: center;
    font-size: calc(10.5px * var(--text-scale));
    line-height: calc(20px * var(--text-scale));
    color: var(--text-tertiary);
  }

  .mm-day {
    height: 26px;
    border: none;
    background: transparent;
    font: inherit;
    font-size: calc(11.5px * var(--text-scale));
    color: var(--text-primary);
    cursor: pointer;
    border-radius: 0;
    position: relative;
  }

  .mm-day.other {
    color: var(--text-tertiary);
  }

  .mm-day.in-view {
    background: var(--accent-dim);
  }

  .mm-day:hover {
    background: var(--bg-overlay);
  }

  .mm-day.today {
    color: var(--on-accent);
    font-weight: 600;
  }

  .mm-day.today::before {
    content: '';
    position: absolute;
    inset: 2px;
    margin: auto;
    width: 22px;
    height: 22px;
    border-radius: 50%;
    background: var(--accent);
    z-index: -1;
  }

  .mm-day.selected:not(.today) {
    box-shadow: inset 0 0 0 1px var(--accent-border);
    border-radius: 4px;
  }

  .mm-day {
    isolation: isolate;
  }
</style>

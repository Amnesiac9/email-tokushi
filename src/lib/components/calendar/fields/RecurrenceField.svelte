<script lang="ts">
  // Repeat: presets ("Every week on Tuesday"), a custom pattern, and when it ends.
  import DateField from './DateField.svelte';
  import type { DayOfWeek, Recurrence } from '$lib/api';
  import { DAYS, dayName, dayOf, describe, presetOf, presets, weekOf, type PresetId } from '$lib/calendar/recurrence';
  import { addMonths, dayKey } from '$lib/calendar/dates';

  let { recurrence, start, onchange, allowNone = true }: {
    recurrence: Recurrence | null;
    /** The event's first day (local). */
    start:      Date;
    onchange:   (r: Recurrence | null) => void;
    /** "Doesn't repeat" can be chosen (not when editing a series). */
    allowNone?: boolean;
  } = $props();

  const options = $derived(presets(start).filter(p => allowNone || p.id !== 'none'));
  let customOpen = $state(false);
  const chosen = $derived<PresetId>(customOpen && recurrence ? 'custom' : presetOf(recurrence, start));
  const showCustom = $derived(chosen === 'custom' && recurrence !== null);

  function pick(id: PresetId) {
    if (id === 'none') {
      customOpen = false;
      onchange(null);
    } else if (id === 'custom') {
      customOpen = true;
      if (!recurrence) onchange(presets(start).find(p => p.id === 'weekly')!.make!());
    } else {
      customOpen = false;
      const made = presets(start).find(p => p.id === id)!.make!();
      onchange({ ...made, until: recurrence?.until ?? null, count: recurrence?.count ?? null });
    }
  }

  function update(change: Partial<Recurrence>) {
    if (recurrence) onchange({ ...recurrence, ...change });
  }

  function setFrequency(frequency: Recurrence['frequency']) {
    const day = dayOf(start);
    const base = { days_of_week: [] as DayOfWeek[], day_of_month: null, week_of_month: null, month: null };
    if (frequency === 'weekly') update({ ...base, frequency, days_of_week: [day] });
    else if (frequency === 'monthly') update({ ...base, frequency, day_of_month: start.getDate() });
    else if (frequency === 'yearly') update({ ...base, frequency, day_of_month: start.getDate(), month: start.getMonth() + 1 });
    else update({ ...base, frequency });
  }

  function toggleDay(day: DayOfWeek) {
    if (!recurrence) return;
    const days = recurrence.days_of_week.includes(day)
      ? recurrence.days_of_week.filter(d => d !== day)
      : [...recurrence.days_of_week, day];
    if (days.length) update({ days_of_week: days });
  }

  const byWeekday = $derived(!!recurrence?.week_of_month);
  function setMonthlyKind(weekday: boolean) {
    if (weekday) update({ day_of_month: null, week_of_month: weekOf(start), days_of_week: [dayOf(start)] });
    else update({ day_of_month: start.getDate(), week_of_month: null, days_of_week: [] });
  }

  const ends = $derived(recurrence?.until ? 'date' : recurrence?.count ? 'count' : 'never');
  function setEnds(kind: string) {
    if (kind === 'never') update({ until: null, count: null });
    else if (kind === 'date') update({ until: dayKey(addMonths(start, 3)), count: null });
    else update({ until: null, count: 10 });
  }

  const unit = { daily: 'day', weekly: 'week', monthly: 'month', yearly: 'year' } as const;
</script>

<div class="recurrence">
  {#if !allowNone && !recurrence}
    <!-- A series whose pattern didn't load: saving keeps the pattern. -->
    <p class="r-summary unknown">Repeats (pattern unchanged)</p>
  {:else}
  <select class="r-select" aria-label="Repeat" value={chosen} onchange={(e) => pick((e.target as HTMLSelectElement).value as PresetId)}>
    {#each options as p (p.id)}
      <option value={p.id}>{p.label}</option>
    {/each}
  </select>

  {#if recurrence}
    {#if showCustom}
      <div class="r-custom">
        <div class="r-row">
          <span>Every</span>
          <input
            class="r-num"
            type="number"
            min="1"
            max="99"
            aria-label="Interval"
            value={recurrence.interval}
            onchange={(e) => update({ interval: Math.max(1, Number((e.target as HTMLInputElement).value) || 1) })}
          />
          <select aria-label="Unit" value={recurrence.frequency} onchange={(e) => setFrequency((e.target as HTMLSelectElement).value as Recurrence['frequency'])}>
            {#each Object.entries(unit) as [value, label] (value)}
              <option {value}>{label}{recurrence.interval > 1 ? 's' : ''}</option>
            {/each}
          </select>
        </div>
        {#if recurrence.frequency === 'weekly'}
          <div class="r-days" role="group" aria-label="Days">
            {#each [...DAYS.slice(1), DAYS[0]] as day (day)}
              <button
                type="button"
                class="r-day"
                class:on={recurrence.days_of_week.includes(day)}
                aria-pressed={recurrence.days_of_week.includes(day)}
                title={dayName(day)}
                onclick={() => toggleDay(day)}
              >{dayName(day, 'short').slice(0, 2)}</button>
            {/each}
          </div>
        {:else if recurrence.frequency === 'monthly' || recurrence.frequency === 'yearly'}
          <div class="r-row">
            <label><input type="radio" checked={!byWeekday} onchange={() => setMonthlyKind(false)} /> On day {start.getDate()}</label>
            <label><input type="radio" checked={byWeekday} onchange={() => setMonthlyKind(true)} /> On the {weekOf(start)} {dayName(dayOf(start))}</label>
          </div>
        {/if}
      </div>
    {/if}

    <div class="r-row r-ends">
      <span>Ends</span>
      <select aria-label="Ends" value={ends} onchange={(e) => setEnds((e.target as HTMLSelectElement).value)}>
        <option value="never">Never</option>
        <option value="date">On a date</option>
        <option value="count">After a number of times</option>
      </select>
      {#if ends === 'date' && recurrence.until}
        <DateField label="Last date" value={recurrence.until} onchange={(v) => update({ until: v })} />
      {:else if ends === 'count'}
        <input
          class="r-num"
          type="number"
          min="1"
          max="999"
          aria-label="Times"
          value={recurrence.count ?? 10}
          onchange={(e) => update({ count: Math.max(1, Number((e.target as HTMLInputElement).value) || 1) })}
        />
        <span>times</span>
      {/if}
    </div>
    <p class="r-summary">{describe(recurrence)}</p>
  {/if}
  {/if}
</div>

<style>
  .recurrence {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }

  select,
  .r-num {
    height: 30px;
    padding: 0 6px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: calc(13px * var(--text-scale));
  }

  .r-select {
    align-self: flex-start;
  }

  .r-num {
    width: 64px;
  }

  .r-custom {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 12px;
    border-radius: 8px;
    background: var(--bg-inset);
  }

  .r-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    font-size: calc(13px * var(--text-scale));
    color: var(--text-secondary);
  }

  .r-row label {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--text-primary);
  }

  .r-days {
    display: flex;
    gap: 4px;
  }

  .r-day {
    width: 32px;
    height: 28px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-secondary);
    font: inherit;
    font-size: calc(12px * var(--text-scale));
    cursor: pointer;
  }

  .r-day.on {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
  }

  .r-summary.unknown {
    padding-top: 7px;
    font-size: calc(13px * var(--text-scale));
  }

  .r-summary {
    margin: 0;
    font-size: calc(12px * var(--text-scale));
    color: var(--text-tertiary);
  }
</style>

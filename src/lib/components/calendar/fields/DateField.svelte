<script lang="ts">
  // A date as a button that opens a month to pick from.  Today says so.
  import MiniMonth from '../MiniMonth.svelte';
  import { dayKey, sameDay } from '$lib/calendar/dates';
  import { clock } from '$lib/stores/clock.svelte';

  let { value, onchange, label, disabled = false }: {
    /** `YYYY-MM-DD` */
    value:     string;
    onchange:  (value: string) => void;
    label:     string;
    disabled?: boolean;
  } = $props();

  let open = $state(false);
  let root = $state<HTMLDivElement | null>(null);

  const date = $derived.by(() => {
    const [y, m, d] = value.split('-').map(Number);
    return new Date(y, m - 1, d);
  });

  const full = $derived(date.toLocaleDateString([], { weekday: 'short', month: 'short', day: 'numeric', year: 'numeric' }));
  const shown = $derived(
    sameDay(date, clock.today) ? `Today, ${date.toLocaleDateString([], { month: 'short', day: 'numeric' })}` : full,
  );

  function onWindowPointerDown(e: PointerEvent) {
    if (open && root && !root.contains(e.target as Node)) open = false;
  }
</script>

<svelte:window onpointerdown={onWindowPointerDown} />

<div class="date-field" bind:this={root}>
  <button
    type="button"
    class="field-btn"
    aria-label="{label}: {full}"
    title={full}
    aria-expanded={open}
    {disabled}
    onclick={() => (open = !open)}
    onkeydown={(e) => e.key === 'Escape' && open && (e.stopPropagation(), (open = false))}
  >
    {shown}
  </button>
  {#if open}
    <div class="date-pop">
      <MiniMonth selected={date} shown={[date]} onpick={(d) => { onchange(dayKey(d)); open = false; }} />
    </div>
  {/if}
</div>

<style>
  .date-field {
    position: relative;
  }

  .field-btn {
    height: 30px;
    padding: 0 10px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: 13px;
    cursor: pointer;
    white-space: nowrap;
  }

  .field-btn:hover:not(:disabled) {
    border-color: var(--border-strong);
  }

  .field-btn:disabled {
    opacity: 0.6;
    cursor: default;
  }

  .date-pop {
    position: absolute;
    top: calc(100% + 4px);
    left: 0;
    z-index: 70;
    width: 248px;
    padding-top: 6px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-muted);
    border-radius: 8px;
    box-shadow: var(--shadow-md);
  }
</style>

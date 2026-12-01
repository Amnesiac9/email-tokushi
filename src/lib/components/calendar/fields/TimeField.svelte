<script lang="ts">
  // A time of day, every 15 minutes (plus the current value if it's between).
  let { value, onchange, label, disabled = false }: {
    /** `HH:MM` */
    value:     string;
    onchange:  (value: string) => void;
    label:     string;
    disabled?: boolean;
  } = $props();

  const pad = (n: number) => String(n).padStart(2, '0');
  const steps = Array.from({ length: 96 }, (_, i) => `${pad(Math.floor(i / 4))}:${pad((i % 4) * 15)}`);
  const options = $derived(steps.includes(value) || !value ? steps : [...steps, value].sort());

  function format(t: string): string {
    const [h, m] = t.split(':').map(Number);
    return new Date(2000, 0, 1, h, m).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  }
</script>

<select
  class="time-field"
  aria-label={label}
  {value}
  {disabled}
  onchange={(e) => onchange((e.target as HTMLSelectElement).value)}
>
  {#each options as t (t)}
    <option value={t}>{format(t)}</option>
  {/each}
</select>

<style>
  .time-field {
    height: 30px;
    padding: 0 6px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: calc(13px * var(--text-scale));
  }

  .time-field:disabled {
    opacity: 0.6;
  }
</style>

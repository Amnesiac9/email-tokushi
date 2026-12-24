<script lang="ts">
  // A time of day, every 15 minutes (plus the current value if it's between).
  // An end time (`from`: its start) lists the day after the start instead,
  // each with how long that makes it, as Outlook does.
  let { value, onchange, label, from, disabled = false }: {
    /** `HH:MM` */
    value:     string;
    /** The start this time ends (`HH:MM`). */
    from?:     string;
    onchange:  (value: string) => void;
    label:     string;
    disabled?: boolean;
  } = $props();

  const pad = (n: number) => String(n).padStart(2, '0');
  const DAY = 24 * 60;
  const minutes = (t: string) => { const [h, m] = t.split(':').map(Number); return h * 60 + m; };
  const steps = Array.from({ length: 96 }, (_, i) => `${pad(Math.floor(i / 4))}:${pad((i % 4) * 15)}`);
  /** Minutes from the start to `t`, over midnight where it's earlier. */
  const after = (start: string, t: string) => (minutes(t) - minutes(start) + DAY) % DAY;

  const options = $derived.by(() => {
    if (!from) return steps.includes(value) || !value ? steps : [...steps, value].sort();
    const start = from;
    const ends = Array.from({ length: DAY / 15 - 1 }, (_, i) => {
      const t = (minutes(start) + (i + 1) * 15) % DAY;
      return `${pad(Math.floor(t / 60))}:${pad(t % 60)}`;
    });
    return ends.includes(value) ? ends : [...ends, value].sort((a, b) => after(start, a) - after(start, b));
  });

  function format(t: string): string {
    const [h, m] = t.split(':').map(Number);
    const time = new Date(2000, 0, 1, h, m).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
    if (!from) return time;
    const length = after(from, t);
    return `${time} (${length < 60 ? `${length} min` : `${Number((length / 60).toFixed(2))} hr`})`;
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
    font-size: 13px;
  }

  .time-field:disabled {
    opacity: 0.6;
  }
</style>

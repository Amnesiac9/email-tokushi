<script lang="ts">
  // Outlook's 25 tag colours as swatches, and (for accounts whose tags are
  // only local) Custom…, which opens the colour picker.
  import { TAG_COLORS } from '$lib/tagColors';
  import { colorPicker } from '$lib/stores/colorPicker.svelte';

  let {
    selected,
    custom = false,
    onpick,
  }: {
    selected: string | null;
    /** Offer any colour (not for Outlook accounts: categories take only these). */
    custom?:  boolean;
    onpick:   (color: string) => void;
  } = $props();

  const current = $derived(selected?.toLowerCase() ?? null);
  const isCustom = $derived(current !== null && !TAG_COLORS.some(t => t.color === current));

  function openCustom(e: MouseEvent) {
    e.stopPropagation();
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    colorPicker.open({
      x: rect.left,
      y: rect.bottom + 4,
      current: selected,
      pick: (color) => { if (color) onpick(color); },
    });
  }
</script>

<div class="grid" role="radiogroup" aria-label="Tag color">
  {#each TAG_COLORS as { name, color } (color)}
    <button
      class="swatch"
      class:selected={current === color}
      style:background={color}
      role="radio"
      aria-checked={current === color}
      aria-label={name}
      title={name}
      type="button"
      onclick={(e) => { e.stopPropagation(); onpick(color); }}
    ></button>
  {/each}
  {#if custom}
    <button
      class="swatch custom"
      class:selected={isCustom}
      style:background={isCustom ? selected : undefined}
      title="Custom color…"
      aria-label="Custom color"
      type="button"
      onclick={openCustom}
    >{#if !isCustom}+{/if}</button>
  {/if}
</div>

<style>
  .grid {
    display: grid;
    grid-template-columns: repeat(9, 14px);
    gap: 5px;
  }

  .swatch {
    width: 14px;
    height: 14px;
    padding: 0;
    border: none;
    border-radius: 50%;
    cursor: pointer;
    transition: transform 80ms, box-shadow 80ms;
  }

  .swatch:hover { transform: scale(1.2); }

  .swatch.selected {
    box-shadow: 0 0 0 2px var(--bg-overlay), 0 0 0 3.5px var(--text-primary);
  }

  .swatch.custom {
    display: flex;
    align-items: center;
    justify-content: center;
    border: 1px dashed var(--border-strong, var(--text-tertiary));
    background: none;
    color: var(--text-tertiary);
    font-size: 11px;
    line-height: 1;
  }
</style>

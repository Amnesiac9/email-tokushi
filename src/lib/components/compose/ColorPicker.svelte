<script lang="ts">
  import { onMount, onDestroy } from 'svelte';

  let {
    currentColor,
    onSelect,
    onclose,
    anchorEl,
    label = 'Text color picker',
    removeLabel = 'Remove color',
    palette,
  }: {
    currentColor: string | null;
    onSelect:     (color: string | null) => void;
    onclose:      () => void;
    anchorEl:     HTMLElement;
    /** The picker's accessible name. */
    label?:       string;
    /** The button that clears the color. */
    removeLabel?: string;
    /** The preset colors (default: text colors). */
    palette?:     string[];
  } = $props();

  // ── Color conversions ───────────────────────────────────────────────────────

  function hsvToRgb(h: number, s: number, v: number): [number, number, number] {
    s /= 100; v /= 100;
    const hi = Math.floor(h / 60) % 6;
    const f  = h / 60 - Math.floor(h / 60);
    const p  = v * (1 - s);
    const q  = v * (1 - f * s);
    const t  = v * (1 - (1 - f) * s);
    const cases: [number, number, number][] = [
      [v, t, p], [q, v, p], [p, v, t],
      [p, q, v], [t, p, v], [v, p, q],
    ];
    return cases[hi].map(c => Math.round(c * 255)) as [number, number, number];
  }

  function rgbToHex(r: number, g: number, b: number): string {
    return '#' + [r, g, b].map(c => c.toString(16).padStart(2, '0')).join('');
  }

  function hexToRgb(hex: string): [number, number, number] | null {
    const clean = hex.replace('#', '').trim();
    if (clean.length !== 6) return null;
    const n = parseInt(clean, 16);
    if (isNaN(n)) return null;
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  }

  // TipTap may return colors as "rgb(r, g, b)" strings
  function parseColor(color: string): [number, number, number] | null {
    const rgb = hexToRgb(color);
    if (rgb) return rgb;
    const m = color.match(/rgb\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*\)/i);
    if (m) return [+m[1], +m[2], +m[3]];
    return null;
  }

  function rgbToHsv(r: number, g: number, b: number): [number, number, number] {
    r /= 255; g /= 255; b /= 255;
    const max = Math.max(r, g, b), min = Math.min(r, g, b), d = max - min;
    let h = 0;
    const s = max === 0 ? 0 : d / max;
    if (d !== 0) {
      if      (max === r) h = ((g - b) / d + 6) % 6;
      else if (max === g) h = (b - r) / d + 2;
      else                h = (r - g) / d + 4;
      h *= 60;
    }
    return [Math.round(h), Math.round(s * 100), Math.round(max * 100)];
  }

  function hsvHex(h: number, s: number, v: number): string {
    return rgbToHex(...hsvToRgb(h, s, v));
  }

  // ── State ───────────────────────────────────────────────────────────────────

  function initHsv(): [number, number, number] {
    if (currentColor) {
      const rgb = parseColor(currentColor);
      if (rgb) return rgbToHsv(...rgb);
    }
    return [0, 100, 100];
  }

  const [h0, s0, v0] = initHsv();
  let hue      = $state(h0);
  let sat      = $state(s0);
  let val      = $state(v0);
  let hexInput = $state(hsvHex(h0, s0, v0).slice(1).toUpperCase());

  // Reactive hex for the preview swatch only (template use)
  const previewHex = $derived(hsvHex(hue, sat, val));

  // ── Preset palette ──────────────────────────────────────────────────────────

  const PALETTE = [
    '#000000', '#3d3d3d', '#737373', '#adadad', '#ffffff',
    '#c0392b', '#e67e22', '#f1c40f', '#d4ac0d', '#c8a882',
    '#27ae60', '#2ecc71', '#2980b9', '#3498db', '#1abc9c',
    '#8e44ad', '#9b59b6', '#e91e63', '#ff5722', '#795548',
  ];

  function pickPreset(color: string) {
    const rgb = hexToRgb(color);
    if (rgb) {
      [hue, sat, val] = rgbToHsv(...rgb);
      hexInput = color.replace('#', '').toUpperCase();
    }
    onSelect(color);
    onclose();
  }

  // ── Color square ───────────────────────────────────────────────────────────

  let squareEl = $state<HTMLDivElement | null>(null);

  function applySquarePos(clientX: number, clientY: number) {
    if (!squareEl) return;
    const rect = squareEl.getBoundingClientRect();
    const x = Math.max(0, Math.min(1, (clientX - rect.left)  / rect.width));
    const y = Math.max(0, Math.min(1, (clientY - rect.top)   / rect.height));
    sat = Math.round(x * 100);
    val = Math.round((1 - y) * 100);
    const h = hsvHex(hue, sat, val);
    hexInput = h.slice(1).toUpperCase();
    onSelect(h);
  }

  function onSquarePointerDown(e: PointerEvent) {
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    applySquarePos(e.clientX, e.clientY);
  }

  function onSquarePointerMove(e: PointerEvent) {
    if (!(e.buttons & 1)) return;
    applySquarePos(e.clientX, e.clientY);
  }

  // ── Hue slider ──────────────────────────────────────────────────────────────

  function onHueChange(e: Event) {
    hue = Number((e.target as HTMLInputElement).value);
    const h = hsvHex(hue, sat, val);
    hexInput = h.slice(1).toUpperCase();
    onSelect(h);
  }

  // ── Hex input ───────────────────────────────────────────────────────────────

  function onHexInput(e: Event) {
    const raw = (e.target as HTMLInputElement).value;
    hexInput = raw;
    if (raw.length === 6) {
      const rgb = hexToRgb(raw);
      if (rgb) {
        [hue, sat, val] = rgbToHsv(...rgb);
        onSelect('#' + raw.toLowerCase());
      }
    }
  }

  // ── Popover position ────────────────────────────────────────────────────────

  let panelEl = $state<HTMLDivElement | null>(null);
  let pos     = $state({ top: 0, left: 0 });

  function reposition() {
    const rect  = anchorEl.getBoundingClientRect();
    const width = 224;
    const left  = Math.max(8, Math.min(rect.left, window.innerWidth - width - 8));
    let top     = rect.bottom + 4;
    if (panelEl) {
      const panelH = panelEl.offsetHeight;
      if (top + panelH > window.innerHeight - 8) {
        top = Math.max(8, rect.top - panelH - 4);
      }
    }
    pos = { top, left };
  }

  function onDocMousedown(e: MouseEvent) {
    if (panelEl && !panelEl.contains(e.target as Node) && !anchorEl.contains(e.target as Node)) {
      onclose();
    }
  }

  function onDocKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') onclose();
  }

  onMount(() => {
    reposition();
    requestAnimationFrame(reposition); // flip above anchor if panel overflows viewport
    document.addEventListener('mousedown', onDocMousedown);
    document.addEventListener('keydown',   onDocKeydown);
  });

  onDestroy(() => {
    document.removeEventListener('mousedown', onDocMousedown);
    document.removeEventListener('keydown',   onDocKeydown);
  });
</script>

<div
  class="color-picker"
  bind:this={panelEl}
  style:top="{pos.top}px"
  style:left="{pos.left}px"
  role="dialog"
  aria-label={label}
>
  <!-- ── Remove color ── -->
  <button
    class="remove-btn"
    class:is-active={!currentColor}
    onclick={() => { onSelect(null); onclose(); }}
    type="button"
  >
    <svg width="9" height="9" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5">
      <line x1="18" y1="6" x2="6" y2="18"/>
      <line x1="6" y1="6" x2="18" y2="18"/>
    </svg>
    {removeLabel}
  </button>

  <div class="sep"></div>

  <!-- ── Preset grid ── -->
  <div class="preset-grid">
    {#each palette ?? PALETTE as color}
      <button
        class="swatch"
        class:is-active={color.toLowerCase() === currentColor?.toLowerCase()}
        style:background={color}
        onclick={() => pickPreset(color)}
        title={color}
        type="button"
      ></button>
    {/each}
  </div>

  <div class="sep"></div>

  <!-- ── Custom HSV picker ── -->
  <div class="custom">
    <!-- Saturation / Value square -->
    <div
      class="sq"
      bind:this={squareEl}
      style:--sq-hue="{hue}deg"
      onpointerdown={onSquarePointerDown}
      onpointermove={onSquarePointerMove}
    >
      <div
        class="sq-cursor"
        style:left="{sat}%"
        style:top="{100 - val}%"
        style:border-color={val > 60 ? 'rgba(0,0,0,0.5)' : 'rgba(255,255,255,0.9)'}
      ></div>
    </div>

    <!-- Hue slider -->
    <input
      class="hue-slider"
      type="range"
      min="0"
      max="360"
      value={hue}
      oninput={onHueChange}
    />

    <!-- Hex input row -->
    <div class="hex-row">
      <div class="hex-swatch" style:background={previewHex}></div>
      <span class="hex-hash">#</span>
      <input
        class="hex-input"
        value={hexInput}
        oninput={onHexInput}
        maxlength="6"
        spellcheck="false"
        placeholder="RRGGBB"
      />
    </div>
  </div>
</div>

<style>
  .color-picker {
    position: fixed;
    z-index: 600;
    background: var(--bg-overlay);
    border: 1px solid var(--border-muted);
    border-radius: 8px;
    padding: 8px;
    box-shadow: var(--shadow-md), 0 10px 28px rgba(0,0,0,0.55);
    display: flex;
    flex-direction: column;
    gap: 7px;
    width: 224px;
    user-select: none;
  }

  .sep {
    height: 1px;
    background: var(--border-subtle);
    margin: 0 -2px;
  }

  /* ── Remove button ── */
  .remove-btn {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 4px 8px;
    border: 1px solid var(--border-muted);
    border-radius: 4px;
    background: transparent;
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    font-family: var(--font-sans);
    cursor: pointer;
    transition: background 80ms, color 80ms;
    text-align: left;
  }

  .remove-btn:hover { background: var(--bg-inset); color: var(--text-secondary); }
  .remove-btn.is-active { border-color: var(--accent-border); color: var(--accent); }

  /* ── Preset swatches ── */
  .preset-grid {
    display: grid;
    grid-template-columns: repeat(5, 1fr);
    gap: 4px;
  }

  .swatch {
    aspect-ratio: 1;
    border-radius: 3px;
    border: 1px solid rgba(255,255,255,0.1);
    cursor: pointer;
    padding: 0;
    transition: transform 80ms;
    position: relative;
  }

  .swatch:hover    { transform: scale(1.15); outline: 2px solid var(--accent); outline-offset: 1px; }
  .swatch.is-active { outline: 2px solid var(--accent); outline-offset: 1px; }

  /* ── Custom picker ── */
  .custom {
    display: flex;
    flex-direction: column;
    gap: 7px;
  }

  /* Sat/Val square */
  .sq {
    width: 100%;
    height: 140px;
    border-radius: 4px;
    border: 1px solid var(--border-subtle);
    position: relative;
    cursor: crosshair;
    touch-action: none;
    flex-shrink: 0;
    /* Three layered gradients: hue base → white overlay → black overlay */
    background:
      linear-gradient(to bottom, transparent 0%, #000 100%),
      linear-gradient(to right,  #fff 0%, transparent 100%),
      hsl(var(--sq-hue), 100%, 50%);
  }

  .sq-cursor {
    position: absolute;
    width: 13px;
    height: 13px;
    border: 2px solid;
    border-radius: 50%;
    box-shadow: 0 0 0 1px rgba(0,0,0,0.35), 0 1px 4px rgba(0,0,0,0.5);
    transform: translate(-50%, -50%);
    pointer-events: none;
    background: transparent;
  }

  /* Hue slider */
  .hue-slider {
    appearance: none;
    -webkit-appearance: none;
    width: 100%;
    height: 12px;
    border-radius: 6px;
    border: 1px solid var(--border-subtle);
    background: linear-gradient(to right,
      #f00 0%, #ff0 17%, #0f0 33%, #0ff 50%,
      #00f 67%, #f0f 83%, #f00 100%
    );
    outline: none;
    cursor: pointer;
    flex-shrink: 0;
  }

  .hue-slider::-webkit-slider-thumb {
    appearance: none;
    -webkit-appearance: none;
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: #fff;
    border: 2px solid rgba(0,0,0,0.3);
    cursor: grab;
    box-shadow: 0 1px 3px rgba(0,0,0,0.5);
  }

  .hue-slider::-moz-range-thumb {
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: #fff;
    border: 2px solid rgba(0,0,0,0.3);
    cursor: grab;
    box-shadow: 0 1px 3px rgba(0,0,0,0.5);
  }

  /* Hex row */
  .hex-row {
    display: flex;
    align-items: center;
    gap: 5px;
  }

  .hex-swatch {
    width: 22px;
    height: 22px;
    border-radius: 3px;
    border: 1px solid var(--border-muted);
    flex-shrink: 0;
  }

  .hex-hash {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    flex-shrink: 0;
    font-family: var(--font-mono);
  }

  .hex-input {
    flex: 1;
    background: var(--bg-inset);
    border: 1px solid var(--border-muted);
    border-radius: 4px;
    color: var(--text-primary);
    font-size: var(--text-xs);
    font-family: var(--font-mono);
    padding: 4px 7px;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    outline: none;
    transition: border-color 80ms;
    user-select: text;
  }

  .hex-input:focus { border-color: var(--accent-border); }
  .hex-input::placeholder { color: var(--text-tertiary); letter-spacing: normal; }
</style>

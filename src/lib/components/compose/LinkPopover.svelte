<script lang="ts">
  // Insert or edit a link (Ctrl+K) in a popover at the text: the text to
  // show, filled with the selected text, and the address. It opens below
  // the text in the top half of the window and above it in the bottom half.
  import { onMount, onDestroy } from 'svelte';

  interface Anchor {
    top:    number;
    bottom: number;
    left:   number;
  }

  let {
    anchor,
    text: initialText = '',
    href: initialHref = '',
    editing = false,
    onsave,
    onremove,
    onclose,
  }: {
    /** Where the text is on screen now (asked again on scroll). */
    anchor:   () => Anchor;
    /** Display text to start with (the selection, or the link's own text). */
    text?:    string;
    href?:    string;
    /** Editing an existing link (offers Remove link). */
    editing?: boolean;
    onsave:   (text: string, href: string) => void;
    onremove?: () => void;
    /** `refocus`: put the cursor back in the text (Escape, Cancel). */
    onclose:  (refocus: boolean) => void;
  } = $props();

  // svelte-ignore state_referenced_locally (starting values; the fields own them from here)
  let text = $state(initialText);
  // svelte-ignore state_referenced_locally
  let href = $state(initialHref);

  /**
   * What the address means: as typed when it has a scheme, `mailto:` for an
   * email address, else a web address (`example.com` → `https://example.com`).
   */
  function normalize(raw: string): string {
    const v = raw.trim();
    if (!v) return '';
    if (/^[a-z][a-z0-9+.-]*:/i.test(v)) return v;
    if (/^[^\s@/]+@[^\s@/]+\.[^\s@/]+$/.test(v)) return `mailto:${v}`;
    return `https://${v.replace(/^\/+/, '')}`;
  }

  const address = $derived(normalize(href));
  /** Only web, email and phone links (no `javascript:` and the like). */
  const valid = $derived(/^(https?:\/\/[^\s]+|mailto:[^\s]+|tel:[+\d][\d\s().-]*)$/i.test(address));

  function save() {
    if (!valid) return;
    // No display text: the address as typed.
    onsave(text.trim() ? text : href.trim().replace(/^mailto:/i, ''), address);
  }

  // ── Position ──
  const WIDTH = 320;
  let panelEl = $state<HTMLDivElement | null>(null);
  let addressEl = $state<HTMLInputElement | null>(null);
  let pos = $state({ top: -9999, left: 0, below: true, arrow: 16 });

  function reposition() {
    const a = anchor();
    const h = panelEl?.offsetHeight ?? 0;
    const below = (a.top + a.bottom) / 2 < window.innerHeight / 2;
    const top = below ? a.bottom + 8 : a.top - h - 8;
    const left = Math.max(8, Math.min(a.left - 16, window.innerWidth - WIDTH - 8));
    pos = {
      top: Math.max(8, Math.min(top, window.innerHeight - h - 8)),
      left,
      below,
      arrow: Math.max(12, Math.min(a.left - left, WIDTH - 20)),
    };
  }

  // The hint line changes the height (and so where it sits above the text).
  $effect(() => {
    void (href.trim() && valid, address);
    requestAnimationFrame(reposition);
  });

  function onDocMousedown(e: MouseEvent) {
    if (panelEl && !panelEl.contains(e.target as Node)) onclose(false);
  }

  function onDocKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      onclose(true);
    }
  }

  onMount(() => {
    reposition();
    // (Svelte's autofocus leaves the focus in the editor.)
    addressEl?.focus();
    document.addEventListener('mousedown', onDocMousedown, true);
    document.addEventListener('keydown', onDocKeydown, true);
    window.addEventListener('scroll', reposition, true);
    window.addEventListener('resize', reposition);
  });

  onDestroy(() => {
    document.removeEventListener('mousedown', onDocMousedown, true);
    document.removeEventListener('keydown', onDocKeydown, true);
    window.removeEventListener('scroll', reposition, true);
    window.removeEventListener('resize', reposition);
  });
</script>

<div
  class="lp"
  class:above={!pos.below}
  role="dialog"
  aria-label={editing ? 'Edit link' : 'Insert link'}
  bind:this={panelEl}
  style:top="{pos.top}px"
  style:left="{pos.left}px"
  style:width="{WIDTH}px"
  style:--arrow="{pos.arrow}px"
>
  <form class="lp-form" onsubmit={(e) => { e.preventDefault(); save(); }}>
    <label class="lp-label" for="link-text">Display text</label>
    <input
      id="link-text"
      class="lp-input"
      bind:value={text}
      placeholder="Text to show (the address if left empty)"
      autocomplete="off"
    />
    <label class="lp-label" for="link-address">Address</label>
    <input
      bind:this={addressEl}
      id="link-address"
      class="lp-input"
      bind:value={href}
      placeholder="https://example.com or name@example.com"
      autocomplete="off"
      spellcheck="false"
    />
    {#if href.trim() && !valid}
      <p class="lp-hint error">Use a web address, an email address or a phone number (tel:).</p>
    {:else if address && address !== href.trim()}
      <p class="lp-hint">Links to {address}</p>
    {/if}
    <div class="lp-actions">
      {#if editing && onremove}
        <button type="button" class="lp-btn lp-remove" onclick={onremove}>Remove link</button>
      {/if}
      <button type="button" class="lp-btn" onclick={() => onclose(true)}>Cancel</button>
      <button type="submit" class="lp-btn primary" disabled={!valid}>{editing ? 'Save' : 'Insert'}</button>
    </div>
  </form>
</div>

<style>
  .lp {
    position: fixed;
    z-index: 600;
    padding: 12px;
    border: 1px solid var(--border-muted);
    border-radius: 8px;
    background: var(--bg-overlay);
    box-shadow: var(--shadow-md), 0 10px 28px rgba(0, 0, 0, 0.3);
  }

  /* The point toward the text. */
  .lp::before {
    content: '';
    position: absolute;
    top: -6px;
    left: var(--arrow);
    width: 10px;
    height: 10px;
    border-left: 1px solid var(--border-muted);
    border-top: 1px solid var(--border-muted);
    background: var(--bg-overlay);
    transform: rotate(45deg);
  }

  .lp.above::before {
    top: auto;
    bottom: -6px;
    transform: rotate(225deg);
  }

  .lp-form {
    display: flex;
    flex-direction: column;
  }

  .lp-label {
    margin-bottom: 4px;
    font-size: var(--text-xs);
    color: var(--text-secondary);
  }

  .lp-label:not(:first-child) { margin-top: 10px; }

  .lp-input {
    height: 28px;
    padding: 0 8px;
    border: 1px solid var(--border-muted);
    border-radius: 5px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: var(--text-sm);
    user-select: text;
  }

  .lp-input:focus {
    outline: none;
    border-color: var(--accent-border);
    box-shadow: 0 0 0 2px var(--accent-dim);
  }

  .lp-hint {
    margin: 5px 0 0;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    overflow-wrap: anywhere;
  }

  .lp-hint.error { color: var(--color-error); }

  .lp-actions {
    display: flex;
    justify-content: flex-end;
    gap: 6px;
    margin-top: 12px;
  }

  .lp-btn {
    height: 26px;
    padding: 0 12px;
    border: 1px solid var(--border-muted);
    border-radius: 5px;
    background: transparent;
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--text-xs);
    cursor: pointer;
    transition: background 0.1s, color 0.1s;
  }

  .lp-btn:hover {
    background: var(--bg-inset);
    color: var(--text-primary);
  }

  .lp-btn.primary {
    border-color: var(--accent-border);
    background: var(--accent-dim);
    color: var(--accent);
  }

  .lp-btn.primary:hover:not(:disabled) {
    border-color: var(--accent);
    background: var(--accent);
    color: var(--on-accent);
  }

  .lp-btn.primary:disabled { opacity: 0.5; cursor: not-allowed; }

  .lp-remove { margin-right: auto; }
</style>

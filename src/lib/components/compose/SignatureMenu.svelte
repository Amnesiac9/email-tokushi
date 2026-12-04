<script lang="ts" module>
  export interface SignatureOption {
    /** The account it belongs to. */
    accountId: string;
    /** Account name shown with it. */
    label:     string;
    html:      string;
  }
</script>

<script lang="ts">
  // Insert signature ▾: the account's signature, and below it, on request,
  // the signatures saved for the other accounts.
  import { onMount, onDestroy } from 'svelte';
  import Icon from '$lib/components/ui/Icon.svelte';

  let {
    anchorEl,
    own,
    others,
    onpick,
    onsetup,
    onclose,
  }: {
    anchorEl: HTMLElement;
    /** The sending account's signatures (one today; none if not set up). */
    own:      SignatureOption[];
    /** Signatures of the other accounts. */
    others:   SignatureOption[];
    onpick:   (html: string) => void;
    /** Open the settings where signatures are written. */
    onsetup:  () => void;
    onclose:  () => void;
  } = $props();

  const WIDTH = 300;
  let showOthers = $state(false);

  /** A line of the signature's text, to tell signatures apart. */
  function sample(html: string): string {
    // A space at each line's end, so lines don't run together.
    const spaced = html.replace(/<br\s*\/?>|<\/(p|div|li|tr|h[1-6])>/gi, ' $&');
    const doc = new DOMParser().parseFromString(spaced, 'text/html');
    const text = (doc.body.textContent ?? '').replace(/\s+/g, ' ').trim();
    return text.length > 80 ? `${text.slice(0, 80)}…` : text || 'Picture only';
  }

  function pick(html: string) {
    onpick(html);
    onclose();
  }

  // ── Position: under the button, or above when there's no room ──
  let panelEl = $state<HTMLDivElement | null>(null);
  let pos     = $state({ top: 0, left: 0 });

  function reposition() {
    const rect = anchorEl.getBoundingClientRect();
    const left = Math.max(8, Math.min(rect.left, window.innerWidth - WIDTH - 8));
    let top = rect.bottom + 4;
    const height = panelEl?.offsetHeight ?? 0;
    if (top + height > window.innerHeight - 8) top = Math.max(8, rect.top - height - 4);
    pos = { top, left };
  }

  $effect(() => {
    void showOthers;
    requestAnimationFrame(reposition);
  });

  function onDocMousedown(e: MouseEvent) {
    if (panelEl && !panelEl.contains(e.target as Node) && !anchorEl.contains(e.target as Node)) onclose();
  }

  function onDocKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    }
  }

  onMount(() => {
    reposition();
    document.addEventListener('mousedown', onDocMousedown);
    document.addEventListener('keydown', onDocKeydown, true);
  });

  onDestroy(() => {
    document.removeEventListener('mousedown', onDocMousedown);
    document.removeEventListener('keydown', onDocKeydown, true);
  });
</script>

{#snippet option(sig: SignatureOption)}
  <button type="button" class="sig-item" role="menuitem" onmousedown={(e) => e.preventDefault()} onclick={() => pick(sig.html)}>
    <span class="sig-name">{sig.label}</span>
    <span class="sig-sample">{sample(sig.html)}</span>
  </button>
{/snippet}

<div
  class="sig-menu"
  role="menu"
  aria-label="Insert signature"
  bind:this={panelEl}
  style:top="{pos.top}px"
  style:left="{pos.left}px"
  style:width="{WIDTH}px"
>
  <div class="sig-heading">Insert signature</div>
  {#each own as sig (sig.accountId)}
    {@render option(sig)}
  {:else}
    <div class="sig-empty">This account has no signature yet.</div>
  {/each}

  {#if others.length}
    <div class="sig-sep"></div>
    <button
      type="button"
      class="sig-item sig-toggle"
      aria-expanded={showOthers}
      onmousedown={(e) => e.preventDefault()}
      onclick={() => (showOthers = !showOthers)}
    >
      <span class="sig-chevron" class:open={showOthers}><Icon name="chevronRight" size={12} strokeWidth={2.5} /></span>
      Signatures from other accounts
      <span class="sig-count">{others.length}</span>
    </button>
    {#if showOthers}
      <div class="sig-others">
        {#each others as sig (sig.accountId)}
          {@render option(sig)}
        {/each}
      </div>
    {/if}
  {/if}

  <div class="sig-sep"></div>
  <button type="button" class="sig-item sig-setup" onmousedown={(e) => e.preventDefault()} onclick={() => { onsetup(); onclose(); }}>
    <Icon name="pencil" size={12} />
    {own.length ? 'Edit signatures…' : 'Set up a signature…'}
  </button>
</div>

<style>
  .sig-menu {
    position: fixed;
    z-index: 600;
    display: flex;
    flex-direction: column;
    max-height: min(420px, calc(100vh - 16px));
    overflow-y: auto;
    padding: 4px;
    border: 1px solid var(--border-muted);
    border-radius: 8px;
    background: var(--bg-overlay);
    box-shadow: var(--shadow-md), 0 10px 28px rgba(0, 0, 0, 0.3);
    font-size: var(--text-sm);
    color: var(--text-primary);
  }

  .sig-heading {
    padding: 5px 8px 4px;
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    color: var(--text-tertiary);
  }

  .sig-item {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 1px;
    width: 100%;
    padding: 6px 8px;
    border: none;
    border-radius: 5px;
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .sig-item:hover,
  .sig-item:focus-visible {
    background: var(--accent-dim);
    outline: none;
  }

  .sig-name { font-weight: var(--weight-medium); }

  .sig-sample {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .sig-empty {
    padding: 6px 8px;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .sig-toggle,
  .sig-setup {
    flex-direction: row;
    align-items: center;
    gap: 6px;
    color: var(--text-secondary);
  }

  .sig-chevron {
    display: flex;
    transition: transform 120ms;
  }

  .sig-chevron.open { transform: rotate(90deg); }

  .sig-count {
    margin-left: auto;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .sig-others {
    margin-left: 12px;
    padding-left: 4px;
    border-left: 1px solid var(--border-subtle);
  }

  .sig-sep {
    height: 1px;
    margin: 4px 2px;
    background: var(--border-subtle);
  }
</style>

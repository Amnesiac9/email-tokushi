<script lang="ts">
  import { type Snippet } from 'svelte';

  let {
    open     = false,
    title    = '',
    onclose,
    body,
    footer,
  }: {
    open?:    boolean;
    title?:   string;
    onclose:  () => void;
    body?:    Snippet;
    footer?:  Snippet;
  } = $props();

  let dialogEl = $state<HTMLDivElement | null>(null);

  // Focus the dialog when it opens (its `autofocus` field if it has one).
  $effect(() => {
    if (open && dialogEl) {
      (dialogEl.querySelector<HTMLElement>('[autofocus]') ?? dialogEl).focus();
    }
  });

  // Close on ESC key.
  $effect(() => {
    if (!open) return;

    function handleKeydown(e: KeyboardEvent) {
      if (e.key === 'Escape') {
        e.preventDefault();
        onclose();
      }
      // Trap Tab within the dialog.
      if (e.key === 'Tab' && dialogEl) {
        const focusable = dialogEl.querySelectorAll<HTMLElement>(
          'button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])'
        );
        const first = focusable[0];
        const last  = focusable[focusable.length - 1];
        if (e.shiftKey) {
          if (document.activeElement === first) { e.preventDefault(); last?.focus(); }
        } else {
          if (document.activeElement === last)  { e.preventDefault(); first?.focus(); }
        }
      }
    }

    window.addEventListener('keydown', handleKeydown);
    return () => window.removeEventListener('keydown', handleKeydown);
  });
</script>

{#if open}
  <!-- Backdrop — uses a button so keyboard (Space/Enter) also closes it -->
  <button class="modal-backdrop" onclick={onclose} aria-label="Close dialog" tabindex="-1"></button>

  <!-- Dialog panel -->
  <div
    class="modal-panel"
    role="dialog"
    aria-modal="true"
    aria-labelledby="modal-title"
    tabindex="-1"
    bind:this={dialogEl}
  >
    <div class="modal-header">
      <span id="modal-title" class="modal-title">{title}</span>
      <button class="modal-close-btn" onclick={onclose} aria-label="Close dialog">
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5">
          <line x1="18" y1="6" x2="6" y2="18"/>
          <line x1="6"  y1="6" x2="18" y2="18"/>
        </svg>
      </button>
    </div>

    <div class="modal-body">
      {#if body}
        {@render body()}
      {/if}
    </div>

    {#if footer}
      <div class="modal-footer">
        {@render footer()}
      </div>
    {/if}
  </div>
{/if}

<style>
  .modal-backdrop {
    position: fixed;
    inset: 0;
    z-index: 1000;
    background: var(--backdrop);
    backdrop-filter: blur(1px);
    border: none;
    padding: 0;
    cursor: default;
  }

  .modal-panel {
    position: fixed;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    z-index: 1001;
    width: min(480px, calc(100vw - 40px));
    background: var(--bg-overlay);
    border: 1px solid var(--border-muted);
    border-radius: 8px;
    box-shadow: var(--shadow-md);
    display: flex;
    flex-direction: column;
    outline: none;
  }

  .modal-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 14px 16px 12px;
    border-bottom: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }

  .modal-title {
    font-size: var(--text-base);
    font-weight: var(--weight-semibold);
    color: var(--text-primary);
    letter-spacing: var(--tracking-tight);
  }

  .modal-close-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 26px;
    height: 26px;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--text-tertiary);
    cursor: pointer;
    transition: background 80ms, color 80ms;
    flex-shrink: 0;
  }

  .modal-close-btn:hover {
    background: var(--bg-inset);
    color: var(--text-primary);
  }

  .modal-body {
    padding: 16px;
    color: var(--text-secondary);
    font-size: var(--text-sm);
    line-height: var(--leading-relaxed);
  }

  .modal-footer {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    padding: 12px 16px;
    border-top: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }
</style>

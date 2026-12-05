<script lang="ts">
  // Above a message in another language: translate it (on this computer),
  // switch between the translation and the original, or stop offering.
  import Icon from '$lib/components/ui/Icon.svelte';
  import { translateStore } from '$lib/stores/translate.svelte';
  import { languageName } from '$lib/translate/languages';
  import type { TranslateProgress } from '$lib/translate/engine';
  import type { MessageBody } from '$lib/api';

  let { messageId, body }: { messageId: number; body: MessageBody } = $props();

  const bar = $derived(translateStore.bar(messageId));

  const mb = (bytes: number) => Math.max(1, Math.round(bytes / 1_000_000));

  function progressText(from: string, p: TranslateProgress | null): string {
    if (p?.phase === 'downloading' && p.total > 0) {
      return `Downloading the ${languageName(from)} translation model (${mb(p.done)} of ${mb(p.total)} MB)…`;
    }
    if (p?.phase === 'translating' && p.total > 1 && p.done > 0) {
      return `Translating from ${languageName(from)}… ${Math.round((p.done / p.total) * 100)}%`;
    }
    return `Translating from ${languageName(from)}…`;
  }
</script>

{#if bar}
  <div class="translate-bar" class:error={bar.kind === 'error'} role="status">
    <Icon name={bar.kind === 'error' ? 'alert' : 'languages'} size={13} />
    {#if bar.kind === 'offer'}
      <span class="text">This message is in {languageName(bar.from)}.</span>
      <button class="primary" onclick={() => translateStore.translate(messageId, body)}>
        Translate to {languageName(bar.to)}
      </button>
      <button onclick={() => translateStore.never(bar.from)} title="Settings → Reading → Translation lists the languages left alone">
        Never translate {languageName(bar.from)}
      </button>
      <button class="close" onclick={() => translateStore.dismiss(messageId)} title="Close" aria-label="Close">
        <Icon name="close" size={12} />
      </button>
    {:else if bar.kind === 'working'}
      <span class="spinner" aria-hidden="true"></span>
      <span class="text">{progressText(bar.from, bar.progress)}</span>
    {:else if bar.kind === 'done'}
      <span class="text">Translated from {languageName(bar.from)} to {languageName(bar.to)}.</span>
      <button onclick={() => translateStore.showOriginal(messageId)}>Show original</button>
    {:else if bar.kind === 'original'}
      <span class="text">Showing the original {languageName(bar.from)}.</span>
      <button class="primary" onclick={() => translateStore.showTranslation(messageId)}>Show translation</button>
    {:else}
      <span class="text" title={bar.error}>Couldn't translate from {languageName(bar.from)}: {bar.error}</span>
      <button onclick={() => translateStore.translate(messageId, body)}>Try again</button>
      <button class="close" onclick={() => translateStore.dismiss(messageId)} title="Close" aria-label="Close">
        <Icon name="close" size={12} />
      </button>
    {/if}
  </div>
{/if}

<style>
  .translate-bar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 12px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--accent-dim);
    color: var(--text-secondary);
    font-size: var(--text-xs);
    flex-shrink: 0;
  }

  .translate-bar > :global(svg) { color: var(--accent); }
  .translate-bar.error > :global(svg) { color: var(--color-error, #d4614e); }

  .text {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  button {
    border: 1px solid var(--accent-border);
    border-radius: 4px;
    padding: 2px 8px;
    background: none;
    color: var(--accent);
    font: inherit;
    font-weight: var(--weight-medium);
    cursor: pointer;
    white-space: nowrap;
  }

  button:hover { background: var(--accent); color: var(--on-accent); }

  button.primary { background: var(--accent); color: var(--on-accent); border-color: var(--accent); }
  button.primary:hover { filter: brightness(1.08); }

  button.close {
    display: flex;
    align-items: center;
    padding: 3px;
    border-color: transparent;
    color: var(--text-tertiary);
  }

  button.close:hover { background: var(--bg-overlay); color: var(--text-primary); }

  .spinner {
    width: 11px;
    height: 11px;
    border: 1.5px solid var(--accent-border);
    border-top-color: var(--accent);
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
    flex-shrink: 0;
  }

  @keyframes spin { to { transform: rotate(360deg); } }
</style>

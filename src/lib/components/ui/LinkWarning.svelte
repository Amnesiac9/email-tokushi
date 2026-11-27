<script lang="ts">
  import Modal from './Modal.svelte';
  import { linkGuard } from '$lib/stores/linkGuard.svelte';
</script>

{#if linkGuard.pending}
  {@const p = linkGuard.pending}
  <Modal open={true} title="Check this link" onclose={() => linkGuard.cancel()}>
    {#snippet body()}
      <p class="lw-text">
        The link's text says <strong>{p.claimed}</strong>, but it goes to <strong>{p.actual}</strong>.
        Emails that do this are often phishing.
      </p>
      <p class="lw-url">{p.href}</p>
    {/snippet}
    {#snippet footer()}
      <button class="modal-btn modal-btn-secondary" onclick={() => linkGuard.cancel()}>Don't open</button>
      <button class="modal-btn modal-btn-primary" onclick={() => linkGuard.proceed()}>Open {p.actual}</button>
    {/snippet}
  </Modal>
{/if}

<style>
  .lw-text {
    margin: 0 0 10px;
    font-size: var(--text-sm);
    color: var(--text-primary);
    line-height: 1.5;
  }

  .lw-url {
    margin: 0;
    padding: 6px 8px;
    border-radius: 4px;
    background: var(--bg-overlay);
    color: var(--text-secondary);
    font-size: var(--text-xs);
    word-break: break-all;
  }
</style>

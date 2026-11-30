<script lang="ts">
  // An account's icon, as chosen in Settings → Appearance: its provider's
  // logo, the first letter of its name, or nothing.
  import ProviderIcon from './ProviderIcon.svelte';
  import type { Account } from '$lib/api';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';

  let { account, size = 20 }: { account: Account; size?: number } = $props();

  const style = $derived(settingsStore.general.accountIcons);
</script>

{#if style === 'logos'}
  <ProviderIcon provider={account.provider} {size} />
{:else if style === 'letters'}
  <span class="letter" style:width="{size}px" style:height="{size}px" style:font-size="{Math.round(size * 0.5)}px" aria-hidden="true">
    {accountStore.name(account).charAt(0).toUpperCase()}
  </span>
{/if}

<style>
  .letter {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    border-radius: 50%;
    background: var(--accent-dim);
    border: 1px solid var(--accent-border);
    color: var(--accent);
    font-weight: var(--weight-semibold);
    line-height: 1;
  }
</style>

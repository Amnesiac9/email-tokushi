<script lang="ts">
  // An account's icon, as chosen in Settings → Appearance: its provider's
  // logo, the first letter of its name in the account's colour, or nothing.
  import ProviderIcon from './ProviderIcon.svelte';
  import Avatar from './Avatar.svelte';
  import type { Account } from '$lib/api';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';

  let { account, size = 20 }: { account: Account; size?: number } = $props();

  const style = $derived(settingsStore.general.accountIcons);
</script>

{#if style === 'logos'}
  <ProviderIcon provider={account.provider} {size} />
{:else if style === 'letters'}
  <Avatar text={[...accountStore.name(account)][0]?.toUpperCase() ?? '?'} color={settingsStore.accountColor(account.id)} {size} />
{/if}

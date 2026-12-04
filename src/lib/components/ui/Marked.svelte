<script lang="ts">
  // Text with the search's words marked.
  import { markParts } from '$lib/search';

  let { text, words = [] }: { text: string; words?: string[] } = $props();

  const parts = $derived(words.length ? markParts(text, words) : null);
</script>

{#if parts}{#each parts as part, i (i)}{#if part.mark}<mark class="search-mark">{part.text}</mark>{:else}{part.text}{/if}{/each}{:else}{text}{/if}

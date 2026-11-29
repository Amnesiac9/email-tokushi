<script lang="ts">
  // Shows the custom color picker where a menu asked for it.
  import ColorPicker from '../compose/ColorPicker.svelte';
  import { colorPicker } from '$lib/stores/colorPicker.svelte';

  let anchor = $state<HTMLDivElement | null>(null);
  const request = $derived(colorPicker.request);
</script>

{#if request}
  <div class="anchor" bind:this={anchor} style:left="{request.x}px" style:top="{request.y}px"></div>
  {#if anchor}
    <ColorPicker
      currentColor={request.current}
      anchorEl={anchor}
      label="Choose a color"
      removeLabel="Default color"
      onSelect={(color) => request.pick(color)}
      onclose={() => colorPicker.close()}
    />
  {/if}
{/if}

<style>
  .anchor {
    position: fixed;
    width: 1px;
    height: 1px;
    pointer-events: none;
  }
</style>

<script lang="ts">
  import { ICONS, type IconName } from './icons';

  let { name, size = 14, color, strokeWidth = 2 }: {
    name:         IconName;
    size?:        number;
    /** Any CSS colour; defaults to the text colour. */
    color?:       string | null;
    strokeWidth?: number;
  } = $props();
</script>

<svg
  class="icon"
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width={strokeWidth}
  stroke-linecap="round"
  stroke-linejoin="round"
  style:color={color ?? undefined}
  aria-hidden="true"
>
  {@html ICONS[name]}
</svg>

<style>
  .icon { flex-shrink: 0; display: block; }
</style>

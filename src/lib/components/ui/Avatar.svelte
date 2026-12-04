<script lang="ts">
  // A round letter icon in a soft colour, mixed with the theme (accounts'
  // letter icons, senders in the message list and search).
  let {
    text,
    color,
    size = 20,
    title,
  }: {
    /** One or two letters. */
    text:   string;
    /** The colour to soften (e.g. `softColor(address)`). */
    color:  string;
    size?:  number;
    title?: string;
  } = $props();
</script>

<span
  class="avatar"
  style:--avatar={color}
  style:width="{size}px"
  style:height="{size}px"
  style:font-size="{Math.round(size * (text.length > 1 ? 0.4 : 0.5))}px"
  {title}
  aria-hidden={title ? undefined : 'true'}
>{text}</span>

<style>
  .avatar {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    border-radius: 50%;
    background: color-mix(in srgb, var(--avatar) 30%, var(--bg-elevated));
    border: 1px solid color-mix(in srgb, var(--avatar) 45%, transparent);
    color: color-mix(in srgb, var(--avatar) 62%, var(--text-primary));
    font-weight: var(--weight-semibold);
    letter-spacing: 0.02em;
    line-height: 1;
    user-select: none;
  }
</style>

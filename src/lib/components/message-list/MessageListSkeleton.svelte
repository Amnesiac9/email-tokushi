<script lang="ts">
  let { count = 8 }: { count?: number } = $props();
</script>

{#each { length: count } as _, i}
  <div class="msg-item" style="pointer-events:none">
    <span class="msg-unread-dot" style="opacity:0"></span>
    <span class="msg-sender skeleton" style="width:{50 + (i % 4) * 12}%;height:12px;display:block"></span>
    <span class="msg-time skeleton" style="width:32px;height:10px;display:block"></span>
    <span class="msg-subject skeleton" style="width:{60 + (i % 3) * 10}%;height:11px;display:block;grid-column:2/4"></span>
    <span class="msg-preview skeleton" style="width:85%;height:10px;display:block;grid-column:2/4"></span>
  </div>
{/each}

<script lang="ts">
  let { onDrag }: { onDrag: (delta: number) => void } = $props();

  let dragging = $state(false);
  let startX = 0;

  function handlePointerDown(e: PointerEvent) {
    dragging = true;
    startX = e.clientX;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    e.preventDefault();
  }

  function handlePointerMove(e: PointerEvent) {
    if (!dragging) return;
    const delta = e.clientX - startX;
    startX = e.clientX;
    onDrag(delta);
  }

  function handlePointerUp() {
    dragging = false;
  }
</script>

<div
  class="pane-resizer"
  class:dragging
  role="separator"
  aria-orientation="vertical"
  onpointerdown={handlePointerDown}
  onpointermove={handlePointerMove}
  onpointerup={handlePointerUp}
  onpointercancel={handlePointerUp}
></div>

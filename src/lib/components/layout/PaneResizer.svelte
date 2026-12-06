<script lang="ts">
  let {
    onDrag,
    onReset,
    direction = 'horizontal',
  }: {
    onDrag: (delta: number) => void;
    /** Double-click: back to the default size. */
    onReset?: () => void;
    direction?: 'horizontal' | 'vertical';
  } = $props();

  let dragging = $state(false);
  let startPos = 0;

  function handlePointerDown(e: PointerEvent) {
    dragging = true;
    startPos = direction === 'vertical' ? e.clientY : e.clientX;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    e.preventDefault();
  }

  function handlePointerMove(e: PointerEvent) {
    if (!dragging) return;
    const pos   = direction === 'vertical' ? e.clientY : e.clientX;
    const delta = pos - startPos;
    startPos    = pos;
    onDrag(delta);
  }

  function handlePointerUp() {
    dragging = false;
  }
</script>

<div
  class="pane-resizer"
  class:vertical={direction === 'vertical'}
  class:dragging
  role="separator"
  aria-orientation={direction === 'vertical' ? 'horizontal' : 'vertical'}
  title={onReset ? 'Drag to resize, double-click to reset' : undefined}
  ondblclick={onReset}
  onpointerdown={handlePointerDown}
  onpointermove={handlePointerMove}
  onpointerup={handlePointerUp}
  onpointercancel={handlePointerUp}
></div>

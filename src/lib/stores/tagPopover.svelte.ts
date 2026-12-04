// The tag list opened from a right-click menu (Tags…), for one message or
// a multi-selection, at the place the menu was opened.
import type { TagTarget } from '$lib/components/message-list/TagPopover.svelte';

interface OpenTags {
  targets: TagTarget[];
  x:       number;
  y:       number;
}

class TagPopoverStore {
  target = $state<OpenTags | null>(null);

  open(targets: TagTarget[], at: { x: number; y: number }) {
    if (targets.length) this.target = { targets, ...at };
  }

  close() {
    this.target = null;
  }
}

export const tagPopover = new TagPopoverStore();

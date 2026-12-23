// The right-click menu: one at a time, shown by `ContextMenu.svelte`.

import type { IconName } from '$lib/components/ui/icons';

export type MenuItem =
  | {
      kind?:     'item';
      label:     string;
      icon?:     IconName;
      /** Shown dimmed on the right (e.g. a shortcut). */
      hint?:     string;
      danger?:   boolean;
      /** In bold (a spelling correction). */
      strong?:   boolean;
      disabled?: boolean;
      /** A check mark (toggles). */
      checked?:  boolean;
      action:    () => void;
    }
  | { kind: 'separator' }
  | { kind: 'header'; label: string }
  /** A row of colour swatches (`null` = default colour). */
  | { kind: 'colors'; label: string; value: string | null; colors: string[]; pick: (color: string | null) => void };

interface OpenMenu {
  x:     number;
  y:     number;
  items: MenuItem[];
}

class ContextMenuStore {
  menu = $state<OpenMenu | null>(null);
  /** Where the last menu opened (for what an item opens next, e.g. Tag…). */
  point = { x: 0, y: 0 };

  /** Show `items` at the pointer (replaces the browser's menu). */
  open(e: MouseEvent, items: MenuItem[]) {
    e.preventDefault();
    e.stopPropagation();
    // Drop separators at the ends or doubled up (items left out conditionally).
    const tidy = items.filter((item, i, all) =>
      item.kind !== 'separator' || (i > 0 && i < all.length - 1 && all[i - 1].kind !== 'separator'));
    this.menu = { x: e.clientX, y: e.clientY, items: tidy };
    this.point = { x: e.clientX, y: e.clientY };
  }

  close() {
    this.menu = null;
  }
}

export const contextMenu = new ContextMenuStore();

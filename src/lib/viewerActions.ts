// The reading pane's action bar: which actions exist (no store imports, so
// settings can use it).

import type { IconName } from '$lib/components/ui/icons';

export type ViewerActionId =
  | 'reply' | 'replyAll' | 'forward' | 'markUnread' | 'flag' | 'pin' | 'tag' | 'addToCalendar' | 'print' | 'report' | 'delete';

export interface ViewerAction {
  id:    ViewerActionId;
  label: string;
  icon:  IconName;
  /** Shown with its label on the bar (others are icon-only). */
  wide?: boolean;
  /** Under "More" until put on the bar (Settings → Reading). */
  more?: boolean;
}

/** Every action, in the default order. */
export const VIEWER_ACTIONS: ViewerAction[] = [
  { id: 'reply',      label: 'Reply',       icon: 'reply',    wide: true },
  { id: 'replyAll',   label: 'Reply all',   icon: 'replyAll', wide: true },
  { id: 'forward',    label: 'Forward',     icon: 'forward',  wide: true },
  { id: 'markUnread', label: 'Mark unread', icon: 'mail' },
  { id: 'flag',       label: 'Flag',        icon: 'flag' },
  { id: 'pin',        label: 'Pin',         icon: 'pin' },
  { id: 'tag',        label: 'Tag',         icon: 'tag' },
  { id: 'addToCalendar', label: 'Add to calendar', icon: 'calendar', more: true },
  { id: 'print',      label: 'Print',       icon: 'printer', more: true },
  { id: 'report',     label: 'Report',      icon: 'shield' },
  { id: 'delete',     label: 'Delete',      icon: 'trash' },
];

export const DEFAULT_VIEWER_ACTIONS: ViewerActionId[] = VIEWER_ACTIONS.filter(a => !a.more).map(a => a.id);


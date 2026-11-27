// Undo for list actions (delete, mark read/unread).  Ctrl+Z undoes the most
// recent one; the latest also shows briefly in a toast with an Undo button.

export interface UndoAction {
  /** Toast text, e.g. "3 messages deleted". */
  label: string;
  /** Reverse the action; throws with a user-facing message on failure. */
  run: () => Promise<void>;
}

const STACK_CAP = 20;
const TOAST_MS  = 8000;

class UndoStore {
  /**
   * The latest action, offered in the toast until it times out.  Raw, so it
   * stays the same object (a deep `$state` would hold a proxy, and the
   * timeout's identity check would never match).
   */
  toast   = $state.raw<UndoAction | null>(null);
  error   = $state<string | null>(null);
  busy    = $state(false);
  private stack: UndoAction[] = [];
  private timer: ReturnType<typeof setTimeout> | null = null;

  get canUndo(): boolean {
    return this.stack.length > 0;
  }

  push(action: UndoAction) {
    this.stack.push(action);
    if (this.stack.length > STACK_CAP) this.stack.shift();
    this.error = null;
    this.show(action);
  }

  /** Undo the most recent action (no-op when there's none). */
  async undo() {
    const action = this.stack.pop();
    if (!action || this.busy) {
      if (action) this.stack.push(action);
      return;
    }
    this.busy = true;
    this.dismiss();
    try {
      await action.run();
    } catch (e) {
      this.error = `Couldn't undo "${action.label}": ${e instanceof Error ? e.message : e}`;
    } finally {
      this.busy = false;
    }
  }

  dismiss() {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    this.toast = null;
  }

  private show(action: UndoAction) {
    if (this.timer) clearTimeout(this.timer);
    this.toast = action;
    this.timer = setTimeout(() => {
      if (this.toast === action) this.toast = null;
    }, TOAST_MS);
  }
}

export const undoStore = new UndoStore();

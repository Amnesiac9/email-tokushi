// Find in the open email: the find bar over the reading pane's email
// (EmailWebView), opened by the viewer's Find button or Ctrl+F there.

class EmailFindStore {
  open  = $state(false);
  /** Kept between emails and openings, as browsers keep it. */
  query = $state('');
  /** Bumped to put the cursor in the find box (and select its text). */
  focusRequest = $state(0);

  show() {
    this.open = true;
    this.focusRequest++;
  }

  close() {
    this.open = false;
  }
}

export const emailFind = new EmailFindStore();

/** Whether keyboard focus is in the reading pane's email (its frame, header or toolbar). */
export function inEmailPane(): boolean {
  return !!(document.activeElement as HTMLElement | null)?.closest('[data-email-pane]');
}

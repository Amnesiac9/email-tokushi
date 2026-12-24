// Times suggested in emails ("How about 1pm today?") that were scheduled or
// dismissed: their bar isn't shown again.

import { PREF_SETTLED_SUGGESTIONS, readPref, writePref } from '$lib/stores/persist';

/** Old emails' suggestions have gone by, so only the latest are kept. */
const KEPT = 200;

class MeetingSuggestions {
  private ids = $state<number[] | null>(null);

  /** By message id. */
  settled(id: number): boolean {
    return (this.ids ?? readPref<number[]>(PREF_SETTLED_SUGGESTIONS) ?? []).includes(id);
  }

  settle(id: number) {
    if (this.settled(id)) return;
    this.ids = [...(this.ids ?? readPref<number[]>(PREF_SETTLED_SUGGESTIONS) ?? []), id].slice(-KEPT);
    writePref(PREF_SETTLED_SUGGESTIONS, this.ids);
  }
}

export const meetingSuggestions = new MeetingSuggestions();

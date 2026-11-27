/**
 * The current date, updated when the day changes, so "Today" / "Yesterday"
 * labels roll over while the app stays open (including after sleep).
 */
class Clock {
  today = $state(new Date());

  constructor() {
    setInterval(() => {
      const now = new Date();
      if (now.toDateString() !== this.today.toDateString()) this.today = now;
    }, 60_000);
  }
}

export const clock = new Clock();

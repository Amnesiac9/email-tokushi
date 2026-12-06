// App updates: looks for a new release shortly after startup and once a day
// (unless turned off in Settings → Updates), and installs one when asked.

import { errorMessage } from '$lib/api';
import { updater, type AvailableUpdate } from '$lib/api/updater';
import { settingsStore } from './settings.svelte';

/** Let startup (sync, first paint) go first. */
const FIRST_CHECK_MS = 15_000;
const CHECK_EVERY_MS = 24 * 60 * 60 * 1000;

class UpdateStore {
  /** The running version. */
  version     = $state('');
  checking    = $state(false);
  installing  = $state(false);
  /** Fraction downloaded while installing (null when the size isn't known). */
  progress    = $state<number | null>(null);
  /** Raw: holds functions, and stays the same object. */
  available   = $state.raw<AvailableUpdate | null>(null);
  lastChecked = $state<Date | null>(null);
  checkError  = $state<string | null>(null);
  installError = $state<string | null>(null);
  /** The version the user said "Later" to: the sidebar notice stays hidden for it. */
  private dismissed = $state<string | null>(null);
  private started = false;

  /** Whether the sidebar shows the update notice. */
  get showNotice(): boolean {
    return this.available !== null && (this.dismissed !== this.available.version || this.installing);
  }

  start() {
    if (this.started) return;
    this.started = true;
    updater.appVersion().then(v => (this.version = v)).catch(e => console.error('Failed to read the app version:', e));
    // Dev builds don't check on their own: installing would replace the dev binary.
    if (import.meta.env.DEV) return;
    const auto = () => {
      if (settingsStore.general.autoUpdate) this.check();
    };
    setTimeout(auto, FIRST_CHECK_MS);
    setInterval(auto, CHECK_EVERY_MS);
  }

  /** Looks for a new release.  Failures show in Settings → Updates only. */
  async check() {
    if (this.checking || this.installing) return;
    this.checking = true;
    this.checkError = null;
    try {
      this.available = await updater.check();
      this.lastChecked = new Date();
    } catch (e) {
      this.checkError = errorMessage(e);
      console.warn('Update check failed:', e);
    } finally {
      this.checking = false;
    }
  }

  /**
   * Downloads and installs the latest release, then restarts Tokushi.  Looks
   * again first: a newer release may have come out since the notice appeared.
   */
  async install() {
    if (!this.available || this.installing || this.checking) return;
    this.installing = true;
    this.installError = null;
    this.progress = null;
    try {
      const update = await updater.check();
      this.available = update;
      this.lastChecked = new Date();
      if (!update) return; // Withdrawn since: nothing newer to install.
      await update.install(p => (this.progress = p));
      await updater.restartApp();
    } catch (e) {
      this.installError = errorMessage(e);
      console.error('Update failed:', e);
    } finally {
      this.installing = false;
    }
  }

  /** Hides the sidebar notice for this version (Settings still offers it). */
  dismiss() {
    if (this.available) this.dismissed = this.available.version;
    this.installError = null;
  }
}

export const updateStore = new UpdateStore();

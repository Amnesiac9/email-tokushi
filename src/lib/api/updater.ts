// ── App updates ──────────────────────────────────────────────────────────────
// Wraps the Tauri updater and process plugins.  Each release publishes a
// signed `latest.json` on GitHub (.github/workflows/release.yml); the updater
// reads it, downloads the installer matching this install (AppImage, .deb,
// .rpm, setup .exe or .msi), checks its signature and runs it.

import { getVersion } from '@tauri-apps/api/app';
import { relaunch } from '@tauri-apps/plugin-process';
import { check, type Update } from '@tauri-apps/plugin-updater';

export interface AvailableUpdate {
  version: string;
  /**
   * Download and install.  `onProgress` gets the fraction downloaded (null
   * when the size isn't known).  On Windows the installer closes Tokushi and
   * starts it again; elsewhere call `restartApp` afterwards.
   */
  install(onProgress?: (fraction: number | null) => void): Promise<void>;
}

/** The last update found; its backend resource is released when replaced. */
let current: Update | null = null;

async function install(update: Update, onProgress?: (fraction: number | null) => void) {
  let total = 0;
  let done = 0;
  await update.downloadAndInstall(event => {
    if (event.event === 'Started') total = event.data.contentLength ?? 0;
    else if (event.event === 'Progress') done += event.data.chunkLength;
    onProgress?.(total > 0 ? Math.min(done / total, 1) : null);
  });
}

export const updater = {
  /** The running version, e.g. "0.1.0". */
  appVersion: (): Promise<string> => getVersion(),

  /** Asks GitHub for a newer release; null when this is the latest. */
  async check(): Promise<AvailableUpdate | null> {
    const update = await check();
    if (current && current !== update) current.close().catch(() => {});
    current = update;
    if (!update) return null;
    return { version: update.version, install: (onProgress) => install(update, onProgress) };
  },

  restartApp: (): Promise<void> => relaunch(),
};

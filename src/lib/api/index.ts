// ── Mail backend API ─────────────────────────────────────────────────────────
// The only module the UI uses to talk to the backend.  Today it wraps the
// generated Tauri bindings (bindings.ts, regenerated from Rust — never edit
// it).  A web/mobile build can provide another `MailBackend` (HTTP +
// WebSocket) with the same shape.

import { convertFileSrc } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { commands, CORE_EVENT, OPEN_EVENT, type ApiError, type CoreEvent, type ErrorKind, type OpenRequest } from './bindings';

export type * from './bindings';

/** Error thrown by every backend call. */
export class BackendError extends Error {
  readonly kind: ErrorKind;

  constructor(e: ApiError) {
    super(e.message);
    this.name = 'BackendError';
    this.kind = e.kind;
  }
}

function isApiError(e: unknown): e is ApiError {
  return typeof e === 'object' && e !== null && 'kind' in e && 'message' in e;
}

function toError(e: unknown): Error {
  if (isApiError(e)) return new BackendError(e);
  return e instanceof Error ? e : new Error(String(e));
}

/** True when `e` is a backend error of the given kind. */
export function isErrorKind(e: unknown, kind: ErrorKind): boolean {
  return e instanceof BackendError && e.kind === kind;
}

/** User-facing message for any thrown value. */
export function errorMessage(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

type Commands = typeof commands;

export type MailBackend = Commands & {
  /** Subscribe to core events; resolves to an unsubscribe function. */
  onEvent(cb: (event: CoreEvent) => void): Promise<() => void>;
  /** A notification was clicked: show this message (or folder). */
  onOpen(cb: (request: OpenRequest) => void): Promise<() => void>;
  /** A downloaded translation engine or model file (a path from `prepareTranslation`). */
  translationFile(path: string): Promise<ArrayBuffer>;
};

/** The scheme the backend serves translation files on (`TRANSLATIONS_SCHEME`, src-tauri/src/lib.rs). */
const TRANSLATIONS_SCHEME = 'tokushi-translations';

function wrap<F extends (...args: never[]) => Promise<unknown>>(fn: F): F {
  return (async (...args: Parameters<F>) => {
    try {
      return await fn(...args);
    } catch (e) {
      throw toError(e);
    }
  }) as F;
}

const wrapped = Object.fromEntries(
  Object.entries(commands).map(([name, fn]) => [name, wrap(fn as (...args: never[]) => Promise<unknown>)]),
) as Commands;

export const api: MailBackend = {
  ...wrapped,
  onEvent: (cb) => listen<CoreEvent>(CORE_EVENT, (e) => cb(e.payload)),
  onOpen: (cb) => listen<OpenRequest>(OPEN_EVENT, (e) => cb(e.payload)),
  translationFile: async (path) => {
    const res = await fetch(convertFileSrc(path, TRANSLATIONS_SCHEME));
    if (!res.ok) throw new Error(`Couldn't read the translation file ${path} (${res.status}).`);
    return res.arrayBuffer();
  },
};

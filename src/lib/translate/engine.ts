// The translation engine: Firefox's Bergamot, in a worker
// (public/bergamot/worker.js).  The backend downloads the engine and models
// the first time a language is needed; they're read through `api` and handed
// to the worker.  Everything runs on this computer.

import { api, type ModelFiles } from '$lib/api';

export interface TranslateProgress {
  /** Downloading models (bytes), or translating (pieces of text). */
  phase: 'downloading' | 'translating';
  done:  number;
  total: number;
}

interface Pending {
  resolve:     (value: unknown) => void;
  reject:      (error: Error) => void;
  onProgress?: (done: number, total: number) => void;
}

let worker: Worker | null = null;
let started: Promise<unknown> | null = null;
/** Models the worker has loaded ("fr-en"). */
let loaded = new Set<string>();
const pending = new Map<number, Pending>();
let nextId = 1;
/** One translation at a time: the worker does one thing at a time anyway. */
let queue: Promise<unknown> = Promise.resolve();

const modelKey = (m: ModelFiles) => `${m.from}-${m.to}`;

function getWorker(): Worker {
  if (worker) return worker;
  const w = new Worker('/bergamot/worker.js');
  w.onmessage = (e: MessageEvent) => {
    const { id, ok, result, error, progress } = e.data;
    const p = pending.get(id);
    if (!p) return;
    if (progress) {
      p.onProgress?.(progress.done, progress.total);
      return;
    }
    pending.delete(id);
    if (ok) p.resolve(result);
    else p.reject(new Error(error));
  };
  // A crash (out of memory, a broken download): start over next time.
  w.onerror = (e) => {
    e.preventDefault();
    stop(new Error(e.message || 'The translation engine stopped.'));
  };
  worker = w;
  return w;
}

function stop(error: Error) {
  worker?.terminate();
  worker = null;
  started = null;
  loaded = new Set();
  for (const p of pending.values()) p.reject(error);
  pending.clear();
}

function call<T>(message: Record<string, unknown>, transfer: Transferable[] = [], onProgress?: Pending['onProgress']): Promise<T> {
  const w = getWorker();
  const id = nextId++;
  return new Promise<T>((resolve, reject) => {
    pending.set(id, { resolve: resolve as (v: unknown) => void, reject, onProgress });
    w.postMessage({ id, ...message }, transfer);
  });
}

async function loadModel(m: ModelFiles) {
  const [model, lex, ...vocab] = await Promise.all([
    api.translationFile(m.model),
    m.lex ? api.translationFile(m.lex) : Promise.resolve(null),
    ...m.vocab.map(v => api.translationFile(v)),
  ]);
  const transfer = [model, ...(lex ? [lex] : []), ...vocab];
  const keys = await call<string[]>(
    { op: 'load', key: modelKey(m), from: m.from, to: m.to, model, lex, vocab, precision: m.precision },
    transfer,
  );
  loaded = new Set(keys);
}

async function run(
  from: string, to: string, texts: string[], html: boolean, onProgress?: (p: TranslateProgress) => void,
): Promise<string[]> {
  // Download what's missing (only the first time for a language).
  const off = await api.onEvent(e => {
    if (e.type === 'translation_download') onProgress?.({ phase: 'downloading', done: e.done, total: e.total });
  });
  let files;
  try {
    files = await api.prepareTranslation(from, to);
  } finally {
    off();
  }

  if (!started) {
    const wasm = await api.translationFile(files.engine);
    started = call({ op: 'init', wasm }, [wasm]);
  }
  try {
    await started;
  } catch (e) {
    stop(e instanceof Error ? e : new Error(String(e)));
    throw e;
  }
  for (const m of files.models) {
    if (!loaded.has(modelKey(m))) await loadModel(m);
  }
  onProgress?.({ phase: 'translating', done: 0, total: texts.length });
  return call<string[]>(
    { op: 'translate', models: files.models.map(modelKey), texts, html },
    [],
    (done, total) => onProgress?.({ phase: 'translating', done, total }),
  );
}

/**
 * Translate each of `texts` (HTML fragments when `html`) from one language
 * to another, in order.  Rejects with the reason when it can't.
 */
export function translateTexts(
  from: string, to: string, texts: string[], html: boolean, onProgress?: (p: TranslateProgress) => void,
): Promise<string[]> {
  const result = queue.then(() => run(from, to, texts, html, onProgress));
  queue = result.catch(() => {});
  return result;
}

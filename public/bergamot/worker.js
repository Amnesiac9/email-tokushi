// Tokushi's translation worker: runs Firefox's Bergamot engine
// (bergamot-translator.js, from Firefox, with the WebAssembly the backend
// downloaded) away from the UI.  Driven by src/lib/translate/engine.ts.
//
// Requests are `{ id, op, ... }`; answers `{ id, ok: true, result }` or
// `{ id, ok: false, error }`, with `{ id, progress: { done, total } }`
// while a translation runs.
//
//   init       { wasm: ArrayBuffer }                     → true
//   load       { key, from, to, model, lex, vocab: ArrayBuffer[], precision }
//                                                        → keys of the loaded models
//   translate  { models: [key] | [key, key], texts: string[], html: boolean }
//                                                        → string[] (same order)
'use strict';

importScripts('bergamot-translator.js');

/** Memory alignment Bergamot expects for each file (as in Firefox). */
const ALIGN = { model: 256, lex: 64, vocab: 64 };

/** Models kept loaded (each takes 30–60 MB); the least recently used goes first. */
const MAX_MODELS = 4;

/** Characters per call to the engine, so long emails report progress. */
const BATCH_CHARS = 3000;

let bergamot = null;
let service = null;
/** key ("fr-en") → TranslationModel, oldest use first. */
const models = new Map();

function init(wasm) {
  return new Promise((resolve, reject) => {
    const module = loadBergamot({
      // Firefox starts at 40 MiB and lets it grow.
      INITIAL_MEMORY: 41_943_040,
      print: () => {},
      printErr: (msg) => console.warn('[bergamot]', msg),
      onAbort: (what) => reject(new Error(`The translation engine stopped (${what}).`)),
      onRuntimeInitialized: async () => {
        // Let `module` finish initialising before it's used.
        await Promise.resolve();
        bergamot = module;
        service = new module.BlockingService({ cacheSize: 0 });
        resolve(true);
      },
      wasmBinary: wasm,
    });
  });
}

/** Copy a file into the engine's memory. */
function aligned(buffer, alignment) {
  const memory = new bergamot.AlignedMemory(buffer.byteLength, alignment);
  memory.getByteArrayView().set(new Uint8Array(buffer));
  return memory;
}

/** Marian's options, as Firefox sets them (it wants this exact indentation). */
function config(precision) {
  const options = {
    'beam-size': '1',
    normalize: '1.0',
    'word-penalty': '0',
    'max-length-break': '128',
    'mini-batch-words': '1024',
    workspace: '128',
    'max-length-factor': '2.0',
    'skip-cost': 'true',
    'cpu-threads': '0',
    quiet: 'true',
    'quiet-translation': 'true',
    'gemm-precision': precision,
    alignment: 'soft',
  };
  const indent = '            ';
  let text = '\n';
  for (const [key, value] of Object.entries(options)) text += `${indent}${key}: ${value}\n`;
  return text + indent;
}

function load({ key, from, to, model, lex, vocab, precision }) {
  if (!bergamot) throw new Error('The translation engine is not started.');
  const existing = models.get(key);
  if (existing) {
    models.delete(key);
    models.set(key, existing);
  } else {
    const vocabs = new bergamot.AlignedMemoryList();
    for (const v of vocab) vocabs.push_back(aligned(v, ALIGN.vocab));
    const m = new bergamot.TranslationModel(
      from, to, config(precision), aligned(model, ALIGN.model), lex ? aligned(lex, ALIGN.lex) : null, vocabs, null,
    );
    models.set(key, m);
    while (models.size > MAX_MODELS) {
      const [oldKey, old] = models.entries().next().value;
      models.delete(oldKey);
      old.delete();
    }
  }
  return [...models.keys()];
}

function translate({ models: keys, texts, html }, report) {
  const chain = keys.map((k) => models.get(k));
  if (chain.length < 1 || chain.length > 2 || chain.some((m) => !m)) throw new Error('The language model is not loaded.');
  const out = new Array(texts.length).fill('');
  // Empty text breaks the engine; it stays empty.
  const todo = texts.map((t, i) => i).filter((i) => texts[i].trim() !== '');
  let next = 0;
  while (next < todo.length) {
    const batch = [];
    let size = 0;
    while (next < todo.length && (batch.length === 0 || size + texts[todo[next]].length <= BATCH_CHARS)) {
      batch.push(todo[next]);
      size += texts[todo[next]].length;
      next++;
    }
    const messages = new bergamot.VectorString();
    const options = new bergamot.VectorResponseOptions();
    let responses = null;
    try {
      for (const i of batch) {
        messages.push_back(texts[i]);
        // HTML needs alignment, to put the tags back around the right words.
        options.push_back({ qualityScores: false, alignment: html, html });
      }
      responses = chain.length === 1
        ? service.translate(chain[0], messages, options)
        : service.translateViaPivoting(chain[0], chain[1], messages, options);
      batch.forEach((i, j) => { out[i] = responses.get(j).getTranslatedText(); });
    } finally {
      messages.delete();
      options.delete();
      responses?.delete();
    }
    report(next, todo.length);
  }
  return out;
}

self.onmessage = async (event) => {
  const { id, op } = event.data;
  try {
    let result;
    if (op === 'init') result = bergamot ? true : await init(event.data.wasm);
    else if (op === 'load') result = load(event.data);
    else if (op === 'translate') result = translate(event.data, (done, total) => self.postMessage({ id, progress: { done, total } }));
    else throw new Error(`Unknown request: ${op}`);
    self.postMessage({ id, ok: true, result });
  } catch (e) {
    // Engine (C++) exceptions arrive as numbers.
    const error = e instanceof Error ? e.message : `The translation engine failed (${String(e)}).`;
    self.postMessage({ id, ok: false, error });
  }
};

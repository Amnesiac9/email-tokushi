// Translating messages in other languages (Settings → Reading → Translation).
// The open message's language is found when its body loads; the bar above
// it (TranslateBar.svelte) offers to translate it, or with "always" it's
// translated straight away.  Translations last until Tokushi closes.

import { SvelteMap, SvelteSet } from 'svelte/reactivity';
import { api, errorMessage, type MessageBody } from '$lib/api';
import { settingsStore } from './settings.svelte';
import { translateTexts, type TranslateProgress } from '$lib/translate/engine';
import { detectionText, translateBody } from '$lib/translate/html';
import { canTranslate, systemLanguage, userLanguages } from '$lib/translate/languages';

export interface Translation {
  from:     string;
  to:       string;
  status:   'working' | 'done' | 'error';
  progress: TranslateProgress | null;
  /** The translated body, once done. */
  body:     MessageBody | null;
  error:    string | null;
}

/** What the bar above a message shows. */
export type TranslateBarState =
  | { kind: 'offer'; from: string; to: string }
  | { kind: 'working'; from: string; to: string; progress: TranslateProgress | null }
  | { kind: 'done'; from: string; to: string }
  | { kind: 'original'; from: string; to: string }
  | { kind: 'error'; from: string; to: string; error: string };

/** Translated bodies kept (the oldest go first). */
const MAX_KEPT = 30;

class TranslateStore {
  /** Each opened message's language (null: unclear, or too little text). */
  private detected = new SvelteMap<number, string | null>();
  private translations = new SvelteMap<number, Translation>();
  /** Translated messages shown as sent for now. */
  private original = new SvelteSet<number>();
  /** Messages whose bar was closed. */
  private dismissed = new SvelteSet<number>();

  /** The language to translate into. */
  get target(): string {
    return settingsStore.general.translateTo || systemLanguage();
  }

  /** Find the language of a message whose body just loaded (and translate it, if set to). */
  async check(id: number, body: MessageBody) {
    if (settingsStore.general.translateMode === 'off') return;
    if (!this.detected.has(id)) {
      const text = detectionText(body);
      const lang = text ? await api.detectLanguage(text).catch(() => null) : null;
      this.detected.set(id, lang);
    }
    if (settingsStore.general.translateMode === 'always' && !this.original.has(id) && !this.current(id)) {
      void this.translate(id, body);
    }
  }

  /** The language a message can be translated from, when it's one you don't read. */
  foreign(id: number): string | null {
    const lang = this.detected.get(id);
    const g = settingsStore.general;
    if (!lang || g.translateMode === 'off' || g.neverTranslate.includes(lang)) return null;
    const to = this.target;
    if (lang === to || userLanguages().includes(lang)) return null;
    return canTranslate(lang, to) ? lang : null;
  }

  /** The translation into the current target, if one was started. */
  private current(id: number): Translation | null {
    const t = this.translations.get(id);
    return t && t.to === this.target ? t : null;
  }

  /** The body to show: the translation, unless the original was asked for. */
  bodyFor(id: number | null): MessageBody | null {
    if (id === null || this.original.has(id)) return null;
    const t = this.current(id);
    return t?.status === 'done' ? t.body : null;
  }

  bar(id: number): TranslateBarState | null {
    const t = this.current(id);
    if (t) {
      const { from, to } = t;
      if (t.status === 'working') return { kind: 'working', from, to, progress: t.progress };
      if (t.status === 'error') {
        return this.dismissed.has(id) ? null : { kind: 'error', from, to, error: t.error ?? 'Translation failed.' };
      }
      return this.original.has(id) ? { kind: 'original', from, to } : { kind: 'done', from, to };
    }
    const from = this.foreign(id);
    if (!from || this.dismissed.has(id)) return null;
    return { kind: 'offer', from, to: this.target };
  }

  async translate(id: number, body: MessageBody) {
    this.original.delete(id);
    this.dismissed.delete(id);
    const existing = this.current(id);
    if (existing && existing.status !== 'error') return;
    const from = existing?.from ?? this.foreign(id);
    if (!from) return;
    const to = this.target;
    const update = (patch: Partial<Translation>) => {
      const t = this.translations.get(id);
      if (t && t.to === to) this.translations.set(id, { ...t, ...patch });
    };
    this.translations.delete(id);
    this.translations.set(id, { from, to, status: 'working', progress: null, body: null, error: null });
    while (this.translations.size > MAX_KEPT) {
      this.translations.delete(this.translations.keys().next().value!);
    }
    try {
      const translated = await translateBody(body, fragments =>
        translateTexts(from, to, fragments, true, progress => update({ progress })),
      );
      update({ status: 'done', body: translated, progress: null });
    } catch (e) {
      update({ status: 'error', error: errorMessage(e), progress: null });
    }
  }

  showOriginal(id: number) {
    this.original.add(id);
  }

  showTranslation(id: number) {
    this.original.delete(id);
  }

  /** Close the offer (or a failure) for this message. */
  dismiss(id: number) {
    this.dismissed.add(id);
  }

  /** Stop offering to translate a language. */
  never(lang: string) {
    const list = settingsStore.general.neverTranslate;
    if (!list.includes(lang)) settingsStore.setGeneral({ neverTranslate: [...list, lang] });
  }
}

export const translateStore = new TranslateStore();

// Languages the translation models cover, and the user's own.

/**
 * Languages Firefox's models translate to and from English (desktop models
 * in Remote Settings, December 2026).  Other pairs go through English.  The
 * backend reads the live list when it downloads, so a language Mozilla
 * drops fails there with a message.
 */
const TRANSLATABLE = new Set([
  'en', 'af', 'ar', 'az', 'be', 'bg', 'bn', 'bs', 'ca', 'cs', 'da', 'de', 'el', 'es', 'et', 'eu', 'fa', 'fi',
  'fr', 'gl', 'gu', 'he', 'hi', 'hr', 'hu', 'id', 'is', 'it', 'ja', 'kn', 'ko', 'lt', 'lv', 'ml', 'mr', 'ms',
  'nb', 'nl', 'pl', 'pt', 'ro', 'ru', 'sk', 'sl', 'sq', 'sr', 'sv', 'ta', 'te', 'th', 'tl', 'tr', 'ug', 'uk',
  'ur', 'vi', 'zh-Hans', 'zh-Hant',
]);

export function canTranslate(from: string, to: string): boolean {
  return from !== to && TRANSLATABLE.has(from) && TRANSLATABLE.has(to);
}

/** Old and alternative codes for the models' languages. */
const ALIASES: Record<string, string> = { no: 'nb', nn: 'nb', iw: 'he', in: 'id', fil: 'tl' };

/** The models' code for a language tag: `en-US` → `en`, `zh-TW` → `zh-Hant`, `no` → `nb`; null if none covers it. */
export function modelLanguage(tag: string): string | null {
  const [lang, ...rest] = tag.toLowerCase().split(/[-_]/);
  if (lang === 'zh') {
    return rest.some(r => ['hant', 'tw', 'hk', 'mo'].includes(r)) ? 'zh-Hant' : 'zh-Hans';
  }
  const code = ALIASES[lang] ?? lang;
  return TRANSLATABLE.has(code) ? code : null;
}

/** The languages this computer is set to, as model codes, most preferred first. */
export function userLanguages(): string[] {
  const tags = navigator.languages?.length ? navigator.languages : [navigator.language];
  return [...new Set(tags.map(modelLanguage).filter((c): c is string => c !== null))];
}

/** The language to translate into when none is chosen: the system's. */
export function systemLanguage(): string {
  return userLanguages()[0] ?? 'en';
}

let names: Intl.DisplayNames | null = null;

/** A language's name in the interface's language ("French", "Traditional Chinese"). */
export function languageName(code: string): string {
  try {
    names ??= new Intl.DisplayNames([navigator.language], { type: 'language' });
    return names.of(code) ?? code;
  } catch {
    return code;
  }
}

/** Languages to translate into, by name. */
export function targetLanguages(): string[] {
  return [...TRANSLATABLE].sort((a, b) => languageName(a).localeCompare(languageName(b)));
}

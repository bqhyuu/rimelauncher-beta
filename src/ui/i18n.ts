/**
 * Multi-language dictionary (20 locales) with 100% key parity across all locales.
 * Zero external i18n dependencies.
 */
import { EN_GB, EN_US } from './locales/en';
import { VI } from './locales/vi';
import { JA, KO, ZH_CN, ZH_TW } from './locales/cjk';
import { DE, ES, FR, IT, PT_BR } from './locales/eu-west';
import { NL, PL, RU, SV, UK } from './locales/eu-north';
import { ID, TH, TR } from './locales/sea-tr';

export type Lang =
  | 'en-US'
  | 'en-GB'
  | 'vi'
  | 'ja'
  | 'ko'
  | 'zh-CN'
  | 'zh-TW'
  | 'es'
  | 'fr'
  | 'de'
  | 'ru'
  | 'pt-BR'
  | 'id'
  | 'th'
  | 'tr'
  | 'pl'
  | 'it'
  | 'nl'
  | 'uk'
  | 'sv';

export interface LocaleInfo {
  code: Lang;
  name: string;
  region: string;
  tag: string;
}

export const LOCALES: LocaleInfo[] = [
  { code: 'en-US', name: 'English', region: 'United States', tag: 'US' },
  { code: 'en-GB', name: 'English', region: 'United Kingdom', tag: 'UK' },
  { code: 'vi', name: 'Tiếng Việt', region: 'Việt Nam', tag: 'VN' },
  { code: 'ja', name: '日本語', region: '日本', tag: 'JP' },
  { code: 'ko', name: '한국어', region: '대한민국', tag: 'KR' },
  { code: 'zh-CN', name: '简体中文', region: '中国大陆', tag: 'CN' },
  { code: 'zh-TW', name: '繁體中文', region: '台灣 / 香港', tag: 'TW' },
  { code: 'es', name: 'Español', region: 'España / LatAm', tag: 'ES' },
  { code: 'fr', name: 'Français', region: 'France', tag: 'FR' },
  { code: 'de', name: 'Deutsch', region: 'Deutschland', tag: 'DE' },
  { code: 'ru', name: 'Русский', region: 'Россия', tag: 'RU' },
  { code: 'pt-BR', name: 'Português', region: 'Brasil', tag: 'BR' },
  { code: 'id', name: 'Bahasa Indonesia', region: 'Indonesia', tag: 'ID' },
  { code: 'th', name: 'ภาษาไทย', region: 'ประเทศไทย', tag: 'TH' },
  { code: 'tr', name: 'Türkçe', region: 'Türkiye', tag: 'TR' },
  { code: 'pl', name: 'Polski', region: 'Polska', tag: 'PL' },
  { code: 'it', name: 'Italiano', region: 'Italia', tag: 'IT' },
  { code: 'nl', name: 'Nederlands', region: 'Nederland', tag: 'NL' },
  { code: 'uk', name: 'Українська', region: 'Україна', tag: 'UA' },
  { code: 'sv', name: 'Svenska', region: 'Sverige', tag: 'SE' },
];

export const DICT: Record<Lang, Record<string, string>> = {
  'en-US': EN_US,
  'en-GB': EN_GB,
  vi: VI,
  ja: JA,
  ko: KO,
  'zh-CN': ZH_CN,
  'zh-TW': ZH_TW,
  es: ES,
  fr: FR,
  de: DE,
  ru: RU,
  'pt-BR': PT_BR,
  id: ID,
  th: TH,
  tr: TR,
  pl: PL,
  it: IT,
  nl: NL,
  uk: UK,
  sv: SV,
};

let currentLang: Lang = 'en-US';

export function normalizeLang(raw?: string | null): Lang {
  if (!raw) return 'en-US';
  if (raw === 'en') return 'en-US';
  const hit = LOCALES.find((l) => l.code.toLowerCase() === raw.toLowerCase());
  return hit ? hit.code : 'en-US';
}

/** Detect the user's primary OS/browser language; fails closed to English (US) if undetermined or unsupported. */
export function detectSystemLang(): Lang {
  try {
    const primary =
      typeof navigator !== 'undefined'
        ? (Array.isArray(navigator.languages) && navigator.languages.length > 0
            ? navigator.languages[0]
            : navigator.language) || ''
        : '';
    const tag = String(primary).trim().toLowerCase().replace(/_/g, '-');
    if (!tag) return 'en-US';
    const exact = LOCALES.find((l) => l.code.toLowerCase() === tag);
    if (exact) return exact.code;
    if (tag === 'en-gb' || tag === 'en-au' || tag === 'en-nz' || tag === 'en-ie' || tag === 'en-za') return 'en-GB';
    if (tag.startsWith('en')) return 'en-US';
    if (tag.startsWith('vi')) return 'vi';
    if (tag.startsWith('ja')) return 'ja';
    if (tag.startsWith('ko')) return 'ko';
    if (tag.startsWith('zh')) {
      if (tag.includes('tw') || tag.includes('hk') || tag.includes('mo') || tag.includes('hant')) {
        return 'zh-TW';
      }
      return 'zh-CN';
    }
    if (tag.startsWith('es')) return 'es';
    if (tag.startsWith('fr')) return 'fr';
    if (tag.startsWith('de')) return 'de';
    if (tag.startsWith('ru')) return 'ru';
    if (tag.startsWith('pt')) return 'pt-BR';
    if (tag.startsWith('id') || tag.startsWith('in')) return 'id';
    if (tag.startsWith('th')) return 'th';
    if (tag.startsWith('tr')) return 'tr';
    if (tag.startsWith('pl')) return 'pl';
    if (tag.startsWith('it')) return 'it';
    if (tag.startsWith('nl')) return 'nl';
    if (tag.startsWith('uk')) return 'uk';
    if (tag.startsWith('sv')) return 'sv';
    return 'en-US';
  } catch {
    return 'en-US';
  }
}

export function localeInfo(lang: Lang): LocaleInfo {
  return LOCALES.find((l) => l.code === lang) || LOCALES[0];
}

export function getLang(): Lang {
  return currentLang;
}

export function t(key: string): string {
  return DICT[currentLang]?.[key] ?? EN_US[key] ?? key;
}

export function tf(key: string, vars: Record<string, string | number>): string {
  let out = t(key);
  for (const [k, v] of Object.entries(vars)) {
    out = out.replaceAll(`{${k}}`, String(v));
  }
  return out;
}

export function applyI18n(lang: Lang, root: ParentNode = document): void {
  currentLang = lang;
  document.documentElement.lang = lang;
  root.querySelectorAll<HTMLElement>('[data-i18n]').forEach((el) => {
    const key = el.dataset.i18n || '';
    const text = t(key);
    if (!text || text === key) return;
    if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
      el.placeholder = text;
    } else if (el.children.length === 0) {
      el.textContent = text;
    } else {
      const tx = el.querySelector<HTMLElement>('.nav-tx');
      if (tx) tx.textContent = text;
    }
  });
  root.querySelectorAll<HTMLElement>('[data-i18n-title]').forEach((el) => {
    const key = el.dataset.i18nTitle || '';
    const text = t(key);
    if (text && text !== key) el.title = text;
  });
  root.querySelectorAll<HTMLElement>('[data-i18n-aria]').forEach((el) => {
    const key = el.dataset.i18nAria || '';
    const text = t(key);
    if (text && text !== key) el.setAttribute('aria-label', text);
  });
}

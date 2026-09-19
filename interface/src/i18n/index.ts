/**
 * GaugeData internationalization.
 *
 * `en.ts` is the complete string catalogue. Every other locale is a
 * `Partial` of it — any missing key falls back to English, so a
 * half-translated locale never breaks the UI. Add a language by dropping a
 * file in ./locales and registering it in LOCALES below.
 *
 * Polaris' own component strings are localized separately, in main.tsx.
 */
import en from './locales/en';
import de from './locales/de';
import fr from './locales/fr';
import es from './locales/es';
import ja from './locales/ja';
import pt from './locales/pt';
import it from './locales/it';
import nl from './locales/nl';

export type TranslationKey = keyof typeof en;

const LOCALES: Record<string, Partial<Record<TranslationKey, string>>> = {
  en,
  de,
  fr,
  es,
  ja,
  pt,
  it,
  nl,
};

/** The languages this dashboard's UI is translated into (for the listing). */
export const SUPPORTED_LOCALES = Object.keys(LOCALES);

/**
 * The merchant's admin language. Shopify injects `Shopify.locale` into
 * embedded apps (e.g. "fr", "pt-BR", "de"); outside Admin we fall back to
 * the browser. Returns the full tag ("pt-BR") — callers that only care
 * about the base language take `.split('-')[0]`.
 */
export const detectLocale = (): string => {
  const shopifyGlobal = (globalThis as { Shopify?: { locale?: string } }).Shopify;
  return String(shopifyGlobal?.locale || navigator.language || 'en');
};

const baseLang = () => detectLocale().toLowerCase().split('-')[0];

type Vars = Record<string, string | number>;

const fill = (template: string, vars?: Vars): string =>
  vars ? template.replace(/\{(\w+)\}/g, (_, k) => String(vars[k] ?? `{${k}}`)) : template;

/** Translate a key into the merchant's language, with `{placeholder}` fill. */
export const t = (key: TranslationKey, vars?: Vars): string => {
  const dict = LOCALES[baseLang()] ?? LOCALES.en;
  return fill(dict[key] ?? en[key] ?? key, vars);
};

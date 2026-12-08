// Every namespace defines German and English text with the same keys; German is the reference
// shape, English and the other languages (see ./locales) must match it key for key. `{name}`
// marks a variable. A plural text is an object with one entry per CLDR plural category of the
// language (Intl.PluralRules); `other` is always required.

/** Supported languages in the order of the language picker. */
export const LANGS = ["de", "en", "zh-Hans", "hi", "es", "ar"] as const;

export type Lang = (typeof LANGS)[number];

export interface Plural {
  readonly zero?: string;
  readonly one?: string;
  readonly two?: string;
  readonly few?: string;
  readonly many?: string;
  readonly other: string;
}

export type Message = string | Plural;

/** Same keys as `D`; a plain text stays a text, a plural stays a plural. */
export type Shape<D> = { readonly [K in keyof D]: D[K] extends string ? string : Plural };

export function defineMessages<const D extends Readonly<Record<string, Message>>>(messages: {
  readonly de: D;
  readonly en: Shape<D>;
}): { readonly de: D; readonly en: Shape<D> } {
  return messages;
}

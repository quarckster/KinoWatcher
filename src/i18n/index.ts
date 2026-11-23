// Interface language: English (default), Russian, Ukrainian.
// Content from the API (titles, plots, genres) stays as the server sends it.

import { load, save } from "../storage";
import { en, type Key } from "./en";
import { ru } from "./ru";
import { uk } from "./uk";

export type Lang = "en" | "ru" | "uk";

/** Plural forms: English uses one/other; Russian and Ukrainian one/few/many. */
export interface Plural {
  one: string;
  few?: string;
  many?: string;
  other?: string;
}

export type Dict = { [K in Key]: (typeof en)[K] extends string ? string : Plural };

const DICTS: { [L in Lang]: Dict } = { en: en as Dict, ru, uk };

/** Language names, each in its own language. */
export const LANGUAGES: { value: Lang; label: string }[] = [
  { value: "en", label: "English" },
  { value: "ru", label: "Русский" },
  { value: "uk", label: "Українська" },
];

function stored(): Lang {
  const v = load("lang");
  return v === "ru" || v === "uk" ? v : "en";
}

let lang: Lang = stored();
const listeners: (() => void)[] = [];

export function getLang(): Lang {
  return lang;
}

export function setLang(l: Lang): void {
  if (l === lang) return;
  lang = l;
  save("lang", l);
  document.documentElement.setAttribute("lang", l);
  listeners.forEach((fn) => fn());
}

/** Called after the language changes (main.ts rebuilds the screens). */
export function onLangChange(fn: () => void): void {
  listeners.push(fn);
}

function fill(s: string, params?: { [k: string]: string | number }): string {
  if (!params) return s;
  return s.replace(/\{(\w+)\}/g, (m, k) => (params[k] !== undefined ? String(params[k]) : m));
}

function entry(key: Key): string | Plural {
  const v = DICTS[lang][key];
  return v !== undefined ? v : (en as Dict)[key];
}

/** Translate `key`, filling `{name}` placeholders. */
export function t(key: Key, params?: { [k: string]: string | number }): string {
  const v = entry(key);
  return fill(typeof v === "string" ? v : v.other || v.many || v.one, params);
}

/** Russian / Ukrainian plural category. */
function slavic(n: number): "one" | "few" | "many" {
  const m10 = n % 10;
  const m100 = n % 100;
  if (m10 === 1 && m100 !== 11) return "one";
  if (m10 >= 2 && m10 <= 4 && (m100 < 12 || m100 > 14)) return "few";
  return "many";
}

/** Translate a plural entry for `n` ({n} is filled in). */
export function tn(key: Key, n: number, params?: { [k: string]: string | number }): string {
  const v = entry(key);
  const p: { [k: string]: string | number } = { n };
  if (params) Object.keys(params).forEach((k) => (p[k] = params[k]));
  if (typeof v === "string") return fill(v, p);
  const form = lang === "en" ? (n === 1 ? v.one : v.other || v.many || v.one) : (v as any)[slavic(n)] || v.many || v.one;
  return fill(form as string, p);
}

/** Short names of audio/subtitle languages (API codes such as "rus"). */
const LANG_ABBR: { [L in Lang]: { [code: string]: string } } = {
  en: { rus: "RU", ukr: "UK", eng: "EN", fre: "FR", ger: "DE", spa: "ES", ita: "IT", jpn: "JA", kor: "KO" },
  ru: { rus: "рус", ukr: "укр", eng: "англ", fre: "фр", ger: "нем", spa: "исп", ita: "ит", jpn: "яп", kor: "кор" },
  uk: { rus: "рос", ukr: "укр", eng: "англ", fre: "фр", ger: "нім", spa: "ісп", ita: "іт", jpn: "яп", kor: "кор" },
};

export function langAbbr(code: string): string {
  return LANG_ABBR[lang][code] || code;
}

document.documentElement.setAttribute("lang", lang);

export type { Key };

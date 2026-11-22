import type { Locale, TranslationParams } from './types';
import { vi } from './vi';
import { en } from './en';

export const LOCALE_STORAGE_KEY = 'eventhub_locale';

const DICTIONARIES = {
  vi,
  en,
} as const;

export function parseLocale(raw: unknown): Locale {
  return raw === 'en' ? 'en' : 'vi';
}

function readStoredLocaleSafe(): { ok: boolean; value: Locale } {
  if (typeof window === 'undefined') {
    return { ok: false, value: 'vi' };
  }
  try {
    return {
      ok: true,
      value: parseLocale(window.localStorage.getItem(LOCALE_STORAGE_KEY)),
    };
  } catch {
    return { ok: false, value: 'vi' };
  }
}

let inMemoryLocale: Locale = readStoredLocaleSafe().value;
const listeners = new Set<() => void>();

export function applyLocaleToDom(locale: Locale): void {
  if (typeof document !== 'undefined') {
    document.documentElement.setAttribute('lang', locale);
  }
}

export function getCurrentLocale(): Locale {
  const stored = readStoredLocaleSafe();
  if (stored.ok) {
    if (stored.value !== inMemoryLocale) {
      inMemoryLocale = stored.value;
    }
    return stored.value;
  }
  return inMemoryLocale;
}

export function setCurrentLocale(locale: Locale): void {
  const normalized = parseLocale(locale);
  inMemoryLocale = normalized;
  if (typeof window !== 'undefined') {
    try {
      window.localStorage.setItem(LOCALE_STORAGE_KEY, normalized);
    } catch {
      // Ignore storage quota / privacy mode errors
    }
  }
  applyLocaleToDom(normalized);
  for (const listener of listeners) {
    listener();
  }
}

export function subscribeLocale(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function getLocaleSnapshot(): Locale {
  return getCurrentLocale();
}

export function getServerLocaleSnapshot(): Locale {
  return 'vi';
}

function lookupPath(root: Record<string, unknown>, path: string): string | null {
  const parts = path.split('.');
  let cur: unknown = root;
  for (const part of parts) {
    if (!cur || typeof cur !== 'object' || !(part in cur)) {
      return null;
    }
    cur = (cur as Record<string, unknown>)[part];
  }
  return typeof cur === 'string' ? cur : null;
}

export function interpolateMessage(template: string, params?: TranslationParams): string {
  if (!params) {
    return template;
  }
  return template.replace(/\{([a-zA-Z0-9_]+)\}/g, (match, key: string) =>
    Object.prototype.hasOwnProperty.call(params, key) ? String(params[key]) : match,
  );
}

export function translate(locale: Locale, key: string, params?: TranslationParams): string {
  const dict = DICTIONARIES[locale] as unknown as Record<string, unknown>;
  const template =
    lookupPath(dict, key) ??
    lookupPath(DICTIONARIES.vi as unknown as Record<string, unknown>, key) ??
    key;
  return interpolateMessage(template, params);
}

// Synchronous DOM lang sync + cross-tab storage synchronization
if (typeof document !== 'undefined') {
  applyLocaleToDom(getCurrentLocale());
}

if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
  window.addEventListener('storage', (event: StorageEvent) => {
    if (event.key !== LOCALE_STORAGE_KEY) {
      return;
    }
    const next = parseLocale(event.newValue);
    if (next !== inMemoryLocale) {
      inMemoryLocale = next;
    }
    applyLocaleToDom(next);
    for (const listener of listeners) {
      listener();
    }
  });
}

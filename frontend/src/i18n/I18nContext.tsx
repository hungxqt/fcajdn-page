import {
  createContext,
  useCallback,
  useContext,
  useMemo,
  useSyncExternalStore,
  type ReactNode,
} from 'react';
import {
  getLocaleSnapshot,
  getServerLocaleSnapshot,
  setCurrentLocale,
  subscribeLocale,
  translate,
} from './localeStore';
import type { LeafPaths, Locale, TranslationParams } from './types';
import type { vi } from './vi';

export type MessageKey = LeafPaths<typeof vi>;

export interface I18nContextValue {
  locale: Locale;
  setLocale: (next: Locale) => void;
  t: (key: MessageKey, params?: TranslationParams) => string;
}

const I18nContext = createContext<I18nContextValue | null>(null);

export function I18nProvider({ children }: { children: ReactNode }) {
  const locale = useSyncExternalStore(subscribeLocale, getLocaleSnapshot, getServerLocaleSnapshot);

  const setLocale = useCallback((next: Locale) => {
    setCurrentLocale(next);
  }, []);

  const t = useCallback(
    (key: MessageKey, params?: TranslationParams) => translate(locale, key, params),
    [locale],
  );

  const value = useMemo<I18nContextValue>(
    () => ({ locale, setLocale, t }),
    [locale, setLocale, t],
  );

  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

// eslint-disable-next-line react-refresh/only-export-components
export function useI18n(): I18nContextValue {
  const ctx = useContext(I18nContext);
  const locale = useSyncExternalStore(subscribeLocale, getLocaleSnapshot, getServerLocaleSnapshot);
  const setLocale = useCallback((next: Locale) => {
    setCurrentLocale(next);
  }, []);
  const t = useCallback(
    (key: MessageKey, params?: TranslationParams) => translate(locale, key, params),
    [locale],
  );

  return useMemo<I18nContextValue>(
    () => ctx ?? { locale, setLocale, t },
    [ctx, locale, setLocale, t],
  );
}

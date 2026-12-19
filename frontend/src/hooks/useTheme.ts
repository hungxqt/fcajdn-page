import { useSyncExternalStore } from 'react';
import {
  getSnapshot,
  setPreference,
  subscribe,
  toggleInkTheme,
  type ThemeSnapshot,
} from '../lib/theme/themeStore';

export interface UseThemeResult extends ThemeSnapshot {
  setPreference: typeof setPreference;
  toggleInkTheme: typeof toggleInkTheme;
}

/** The theme preference, the rendered theme and the Ink flag. Works without a provider. */
export function useTheme(): UseThemeResult {
  const snapshot = useSyncExternalStore(subscribe, getSnapshot, getSnapshot);
  return { ...snapshot, setPreference, toggleInkTheme };
}

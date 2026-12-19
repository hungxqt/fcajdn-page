import { THEME_COLOR } from './palette.generated';

/** What the user picked. `system` follows `prefers-color-scheme`. */
export type ThemePreference = 'system' | 'light' | 'ink';
/** What the page renders (`<html data-theme>`). */
export type ResolvedTheme = 'light' | 'ink';

/** Browser-only storage (no backend sync). src/theme/theme-init.js reads the same key before first paint. */
export const THEME_STORAGE_KEY = 'fcaj:theme';

const SYSTEM_DARK_QUERY = '(prefers-color-scheme: dark)';

export function parseThemePreference(raw: unknown): ThemePreference {
  return raw === 'system' || raw === 'light' || raw === 'ink' ? raw : 'system';
}

/** The stored preference; `system` when nothing valid is stored, `fallback` when storage is unavailable. */
export function readStoredPreference(fallback: ThemePreference = 'system'): ThemePreference {
  try {
    return parseThemePreference(window.localStorage.getItem(THEME_STORAGE_KEY));
  } catch {
    return fallback;
  }
}

export function writeStoredPreference(preference: ThemePreference): void {
  try {
    window.localStorage.setItem(THEME_STORAGE_KEY, preference);
  } catch {
    // Storage can be blocked or full; the choice still applies to this page.
  }
}

/** The OS color-scheme query, or null where matchMedia is missing. */
export function systemDarkQuery(): MediaQueryList | null {
  if (typeof window.matchMedia !== 'function') return null;
  try {
    return window.matchMedia(SYSTEM_DARK_QUERY);
  } catch {
    return null;
  }
}

export function systemPrefersDark(): boolean {
  return systemDarkQuery()?.matches ?? false;
}

/**
 * The init script writes `data-ink-theme` from settings.theme.ink_theme_enabled. A missing
 * attribute (the script failed to load) counts as disabled: Light, controls hidden.
 */
export function readInkEnabled(): boolean {
  return document.documentElement.dataset.inkTheme === 'enabled';
}

export function resolveTheme(
  preference: ThemePreference,
  systemDark: boolean,
  inkEnabled: boolean,
): ResolvedTheme {
  if (!inkEnabled) return 'light';
  if (preference === 'system') return systemDark ? 'ink' : 'light';
  return preference;
}

/** Writes `data-theme` and the `color-scheme` and `theme-color` metas, as theme-init.js does. */
export function applyResolvedTheme(resolved: ResolvedTheme): void {
  document.documentElement.setAttribute('data-theme', resolved);
  document
    .querySelector('meta[name="color-scheme"]')
    ?.setAttribute('content', resolved === 'ink' ? 'dark' : 'light');
  document.querySelector('meta[name="theme-color"]')?.setAttribute('content', THEME_COLOR[resolved]);
}

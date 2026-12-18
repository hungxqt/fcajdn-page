import {
  applyResolvedTheme,
  parseThemePreference,
  readInkEnabled,
  readStoredPreference,
  resolveTheme,
  systemDarkQuery,
  systemPrefersDark,
  THEME_STORAGE_KEY,
  writeStoredPreference,
  type ResolvedTheme,
  type ThemePreference,
} from './themePreference';
import {
  applyThemeInstantly,
  runThemeTransition,
  type ThemeTransitionOrigin,
} from './themeTransition';

/** Theme state read through `useTheme()` (useSyncExternalStore); no provider needed. */
export interface ThemeSnapshot {
  readonly preference: ThemePreference;
  readonly resolvedTheme: ResolvedTheme;
  /** From `<html data-ink-theme>`, written by /theme-init.js. False hides every theme control. */
  readonly inkEnabled: boolean;
}

export interface SetPreferenceOptions {
  /** Where the ink spread starts, usually the click point. */
  origin?: ThemeTransitionOrigin;
}

type Listener = () => void;

const listeners = new Set<Listener>();
/** What React renders. Changes only when a theme change is applied to the page. */
let snapshot: ThemeSnapshot | null = null;
/** The newest requested state. Ahead of `snapshot` while a transition waits for its DOM update. */
let latest: ThemeSnapshot | null = null;
let detachListeners: (() => void) | null = null;

function computeState(preference: ThemePreference, inkEnabled: boolean): ThemeSnapshot {
  return {
    preference,
    inkEnabled,
    resolvedTheme: resolveTheme(preference, systemPrefersDark(), inkEnabled),
  };
}

function sameState(a: ThemeSnapshot, b: ThemeSnapshot): boolean {
  return (
    a.preference === b.preference &&
    a.resolvedTheme === b.resolvedTheme &&
    a.inkEnabled === b.inkEnabled
  );
}

export function getSnapshot(): ThemeSnapshot {
  if (!snapshot) {
    snapshot = computeState(readStoredPreference(), readInkEnabled());
    latest = snapshot;
  }
  return snapshot;
}

function getLatest(): ThemeSnapshot {
  getSnapshot();
  return latest as ThemeSnapshot;
}

/** Applies the newest requested state. Every pending update applies the same state, so order never matters. */
function applyLatest(): void {
  const next = getLatest();
  applyResolvedTheme(next.resolvedTheme);
  if (snapshot && sameState(snapshot, next)) return;
  snapshot = next;
  for (const listener of [...listeners]) listener();
}

/** OS, cross-tab and bfcache changes: recompute and apply without animation. */
function resync(): void {
  const current = getLatest();
  latest = computeState(readStoredPreference(), current.inkEnabled);
  applyThemeInstantly(applyLatest);
}

function attachListeners(): () => void {
  const media = systemDarkQuery();
  const onSystemChange = () => {
    if (getLatest().preference === 'system') resync();
  };
  const onStorage = (event: StorageEvent) => {
    if (event.key === THEME_STORAGE_KEY || event.key === null) resync();
  };
  const onPageShow = (event: PageTransitionEvent) => {
    if (event.persisted) resync();
  };
  media?.addEventListener?.('change', onSystemChange);
  window.addEventListener('storage', onStorage);
  window.addEventListener('pageshow', onPageShow);
  return () => {
    media?.removeEventListener?.('change', onSystemChange);
    window.removeEventListener('storage', onStorage);
    window.removeEventListener('pageshow', onPageShow);
  };
}

export function subscribe(listener: Listener): () => void {
  listeners.add(listener);
  if (!detachListeners) detachListeners = attachListeners();
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0 && detachListeners) {
      detachListeners();
      detachListeners = null;
    }
  };
}

/**
 * Store a user choice and apply it. The ink spread runs only when the rendered theme
 * changes. With Ink disabled this is a no-op and the stored value is kept.
 */
export function setPreference(next: ThemePreference, options: SetPreferenceOptions = {}): void {
  const current = getLatest();
  if (!current.inkEnabled) return;
  const preference = parseThemePreference(next);
  writeStoredPreference(preference);
  latest = computeState(preference, true);
  if (latest.resolvedTheme !== current.resolvedTheme) {
    void runThemeTransition(applyLatest, { origin: options.origin });
  } else if (getSnapshot().resolvedTheme !== latest.resolvedTheme) {
    // A transition started by an earlier click has not applied its DOM update yet.
    applyThemeInstantly(applyLatest);
  } else {
    applyLatest();
  }
}

/** The quick toggle: the explicit opposite of the newest requested theme, so rapid clicks alternate. */
export function toggleInkTheme(options: SetPreferenceOptions = {}): void {
  setPreference(getLatest().resolvedTheme === 'ink' ? 'light' : 'ink', options);
}

/** Test-only: forget the cached state and detach the window listeners. */
export function resetThemeStoreForTests(): void {
  detachListeners?.();
  detachListeners = null;
  listeners.clear();
  snapshot = null;
  latest = null;
}

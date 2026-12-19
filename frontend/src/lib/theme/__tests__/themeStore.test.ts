import { act, render, screen } from '@testing-library/react';
import { createElement } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTheme } from '../../../hooks/useTheme';
import { THEME_COLOR } from '../palette.generated';
import { readStoredPreference, THEME_STORAGE_KEY } from '../themePreference';
import {
  getSnapshot,
  resetThemeStoreForTests,
  setPreference,
  subscribe,
  toggleInkTheme,
} from '../themeStore';
import {
  flushMicrotasks,
  installMatchMedia,
  installViewTransitionFakes,
  type MatchMediaFake,
  type ViewTransitionFakes,
} from './viewTransitionFakes';

const root = document.documentElement;

function meta(name: string) {
  return document.head.querySelector(`meta[name="${name}"]`)?.getAttribute('content');
}

function expectRendered(theme: 'light' | 'ink') {
  expect(root.getAttribute('data-theme')).toBe(theme);
  expect(meta('color-scheme')).toBe(theme === 'ink' ? 'dark' : 'light');
  expect(meta('theme-color')).toBe(THEME_COLOR[theme]);
}

function Probe() {
  const { preference, resolvedTheme, inkEnabled } = useTheme();
  return createElement('output', { 'aria-label': 'theme' }, `${preference}/${resolvedTheme}/${inkEnabled ? 'on' : 'off'}`);
}

describe('theme store (useSyncExternalStore)', () => {
  let media: MatchMediaFake;

  beforeEach(() => {
    resetThemeStoreForTests();
    window.localStorage.clear();
    root.setAttribute('data-ink-theme', 'enabled');
    root.removeAttribute('data-theme');
    document.head.querySelectorAll('meta[name="color-scheme"], meta[name="theme-color"]').forEach((m) => m.remove());
    document.head.insertAdjacentHTML(
      'beforeend',
      '<meta name="theme-color" content="#ffffff" /><meta name="color-scheme" content="light" />',
    );
    media = installMatchMedia(false);
  });

  afterEach(() => {
    resetThemeStoreForTests();
    media.restore();
    root.removeAttribute('data-ink-theme');
    root.removeAttribute('data-theme');
    window.localStorage.clear();
    vi.restoreAllMocks();
  });

  it('defaults to System and reads valid stored values only', () => {
    expect(getSnapshot()).toEqual({ preference: 'system', resolvedTheme: 'light', inkEnabled: true });
    expect(getSnapshot()).toBe(getSnapshot());

    window.localStorage.setItem(THEME_STORAGE_KEY, 'ink');
    resetThemeStoreForTests();
    expect(getSnapshot()).toEqual({ preference: 'ink', resolvedTheme: 'ink', inkEnabled: true });

    for (const invalid of ['dark', 'INK', '', '{"theme":"ink"}']) {
      window.localStorage.setItem(THEME_STORAGE_KEY, invalid);
      resetThemeStoreForTests();
      expect(getSnapshot().preference).toBe('system');
    }
  });

  it('falls back to System when storage is unavailable, and still applies a choice', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new DOMException('blocked', 'SecurityError');
    });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new DOMException('full', 'QuotaExceededError');
    });
    expect(readStoredPreference()).toBe('system');
    expect(getSnapshot().preference).toBe('system');
    expect(() => setPreference('ink')).not.toThrow();
    expect(getSnapshot().resolvedTheme).toBe('ink');
    expectRendered('ink');

    // Re-subscribing (back from a presenter) keeps the in-memory choice the storage cannot hold.
    subscribe(() => undefined)();
    const unsubscribe = subscribe(() => undefined);
    expect(getSnapshot()).toEqual({ preference: 'ink', resolvedTheme: 'ink', inkEnabled: true });
    expectRendered('ink');
    unsubscribe();
  });

  it('persists a choice and applies it to <html> and the metas (no View Transition support)', () => {
    setPreference('ink');
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe('ink');
    expect(getSnapshot()).toEqual({ preference: 'ink', resolvedTheme: 'ink', inkEnabled: true });
    expectRendered('ink');

    setPreference('light');
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe('light');
    expectRendered('light');

    setPreference('system');
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe('system');
    expect(getSnapshot()).toEqual({ preference: 'system', resolvedTheme: 'light', inkEnabled: true });
  });

  describe('with View Transitions', () => {
    let vt: ViewTransitionFakes;

    beforeEach(() => {
      vt = installViewTransitionFakes();
    });

    afterEach(async () => {
      for (const transition of vt.transitions) transition.finish();
      await flushMicrotasks();
      vt.restore();
    });

    it('animates only user choices that change the rendered theme', async () => {
      setPreference('ink', { origin: { x: 5, y: 6 } });
      expect(vt.start).toHaveBeenCalledTimes(1);
      await flushMicrotasks();
      expectRendered('ink');
      vt.transitions[0].settle();
      await flushMicrotasks();
      expect(vt.animate.mock.calls[0][0][0]).toMatchObject({ '--ink-x': '5px', '--ink-y': '6px' });

      // Explicit Ink to System on a dark OS keeps Ink rendered: no transition.
      media.setDark(true);
      setPreference('system');
      expect(vt.start).toHaveBeenCalledTimes(1);
      expect(getSnapshot()).toEqual({ preference: 'system', resolvedTheme: 'ink', inkEnabled: true });

      setPreference('light');
      expect(vt.start).toHaveBeenCalledTimes(2);
      await flushMicrotasks();
      expectRendered('light');
    });

    it('never animates on init, OS changes, other tabs or bfcache restores', async () => {
      const unsubscribe = subscribe(() => undefined);
      expect(getSnapshot().resolvedTheme).toBe('light');

      media.setDark(true);
      expect(getSnapshot().resolvedTheme).toBe('ink');
      expectRendered('ink');

      window.localStorage.setItem(THEME_STORAGE_KEY, 'light');
      window.dispatchEvent(new StorageEvent('storage', { key: THEME_STORAGE_KEY, newValue: 'light' }));
      expect(getSnapshot()).toEqual({ preference: 'light', resolvedTheme: 'light', inkEnabled: true });
      expectRendered('light');

      window.localStorage.setItem(THEME_STORAGE_KEY, 'ink');
      window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }));
      expect(getSnapshot().preference).toBe('ink');
      expectRendered('ink');

      await flushMicrotasks();
      expect(vt.start).not.toHaveBeenCalled();
      unsubscribe();
    });

    it('alternates rapid quick-toggle clicks and ends on the last one', async () => {
      for (let i = 0; i < 5; i += 1) toggleInkTheme({ origin: { x: 1, y: 1 } });
      expect(vt.start).toHaveBeenCalledTimes(5);
      expect(vt.transitions.slice(0, 4).every((t) => t.skipTransition.mock.calls.length === 1)).toBe(true);
      expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe('ink');
      await flushMicrotasks(10);
      expect(getSnapshot()).toEqual({ preference: 'ink', resolvedTheme: 'ink', inkEnabled: true });
      expectRendered('ink');

      // The sixth click goes back to the light OS scheme: System, not a pinned Light.
      toggleInkTheme({ origin: { x: 1, y: 1 } });
      expect(vt.start).toHaveBeenCalledTimes(6);
      await flushMicrotasks(10);
      expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe('system');
      expect(getSnapshot()).toEqual({ preference: 'system', resolvedTheme: 'light', inkEnabled: true });
      expectRendered('light');
    });
  });

  it.each([
    { os: 'light', away: 'ink', back: 'light' },
    { os: 'dark', away: 'light', back: 'ink' },
  ] as const)('the quick toggle pins the opposite of a $os OS and returns to System (dark-mode-toggle)', ({ os, away, back }) => {
    media.setDark(os === 'dark');
    toggleInkTheme();
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe(away);
    expect(getSnapshot()).toEqual({ preference: away, resolvedTheme: away, inkEnabled: true });

    toggleInkTheme();
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe('system');
    expect(getSnapshot()).toEqual({ preference: 'system', resolvedTheme: back, inkEnabled: true });
    expectRendered(back);
  });

  it('keeps a quick-toggle choice that the OS later matches', () => {
    const unsubscribe = subscribe(() => undefined);
    toggleInkTheme();
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe('ink');

    // The OS turns dark at sunset: the stored Ink now equals it and stays stored.
    media.setDark(true);
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe('ink');
    expect(getSnapshot()).toEqual({ preference: 'ink', resolvedTheme: 'ink', inkEnabled: true });

    // Toggling now targets Light, which differs from the dark OS, so Light is pinned.
    toggleInkTheme();
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe('light');
    expect(getSnapshot()).toEqual({ preference: 'light', resolvedTheme: 'light', inkEnabled: true });
    unsubscribe();
  });

  it('applies OS and cross-tab changes missed while nothing was subscribed', () => {
    const listener = vi.fn();
    // A theme control is mounted, then a presenter or kiosk route unmounts every one of them.
    let unsubscribe = subscribe(listener);
    expect(getSnapshot()).toEqual({ preference: 'system', resolvedTheme: 'light', inkEnabled: true });
    unsubscribe();
    expect(media.darkListeners.size).toBe(0);

    media.setDark(true);
    expect(getSnapshot().resolvedTheme).toBe('light');
    unsubscribe = subscribe(listener);
    expect(getSnapshot()).toEqual({ preference: 'system', resolvedTheme: 'ink', inkEnabled: true });
    expectRendered('ink');
    expect(listener).toHaveBeenCalledTimes(1);
    unsubscribe();

    // Another tab stores Light while nothing listens for the storage event.
    window.localStorage.setItem(THEME_STORAGE_KEY, 'light');
    unsubscribe = subscribe(listener);
    expect(getSnapshot()).toEqual({ preference: 'light', resolvedTheme: 'light', inkEnabled: true });
    expectRendered('light');
    expect(listener).toHaveBeenCalledTimes(2);

    // Nothing was missed: a later subscriber changes nothing.
    const other = subscribe(() => undefined);
    expect(listener).toHaveBeenCalledTimes(2);
    other();
    unsubscribe();
  });

  it('follows the OS live only while the preference is System', () => {
    const unsubscribe = subscribe(() => undefined);
    media.setDark(true);
    expect(getSnapshot().resolvedTheme).toBe('ink');

    setPreference('light');
    media.setDark(false);
    media.setDark(true);
    expect(getSnapshot()).toEqual({ preference: 'light', resolvedTheme: 'light', inkEnabled: true });
    unsubscribe();
  });

  it('ignores a bfcache pageshow without persisted and unrelated storage keys', () => {
    const unsubscribe = subscribe(() => undefined);
    expect(getSnapshot().preference).toBe('system');
    window.localStorage.setItem(THEME_STORAGE_KEY, 'ink');
    window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: false }));
    window.dispatchEvent(new StorageEvent('storage', { key: 'fcaj:other', newValue: 'x' }));
    expect(getSnapshot().preference).toBe('system');
    unsubscribe();
  });

  it('attaches window listeners on the first subscriber and detaches them on the last', () => {
    const add = vi.spyOn(window, 'addEventListener');
    const remove = vi.spyOn(window, 'removeEventListener');
    const a = subscribe(() => undefined);
    const b = subscribe(() => undefined);
    expect(add.mock.calls.filter(([type]) => type === 'storage')).toHaveLength(1);
    expect(add.mock.calls.filter(([type]) => type === 'pageshow')).toHaveLength(1);
    expect(media.darkListeners.size).toBe(1);
    a();
    expect(remove).not.toHaveBeenCalledWith('storage', expect.any(Function));
    b();
    expect(remove.mock.calls.filter(([type]) => type === 'storage')).toHaveLength(1);
    expect(remove.mock.calls.filter(([type]) => type === 'pageshow')).toHaveLength(1);
    expect(media.darkListeners.size).toBe(0);
  });

  it.each([['disabled'], [null]])('forces Light and keeps the stored value when data-ink-theme is %s', (flag) => {
    if (flag) root.setAttribute('data-ink-theme', flag);
    else root.removeAttribute('data-ink-theme');
    window.localStorage.setItem(THEME_STORAGE_KEY, 'ink');
    media.setDark(true);

    expect(getSnapshot()).toEqual({ preference: 'ink', resolvedTheme: 'light', inkEnabled: false });
    setPreference('light');
    toggleInkTheme();
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe('ink');
    expect(getSnapshot().resolvedTheme).toBe('light');
  });

  it('re-renders useTheme() consumers on every change', () => {
    render(createElement(Probe));
    expect(screen.getByRole('status', { name: 'theme' })).toHaveTextContent('system/light/on');
    act(() => setPreference('ink'));
    expect(screen.getByRole('status', { name: 'theme' })).toHaveTextContent('ink/ink/on');
    act(() => {
      window.localStorage.setItem(THEME_STORAGE_KEY, 'light');
      window.dispatchEvent(new StorageEvent('storage', { key: THEME_STORAGE_KEY, newValue: 'light' }));
    });
    expect(screen.getByRole('status', { name: 'theme' })).toHaveTextContent('light/light/on');
  });
});

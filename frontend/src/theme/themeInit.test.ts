/// <reference types="vite/client" />
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import source from './theme-init.js?raw';
import { THEME_COLOR } from '../lib/theme/palette.generated';

// Same strings as src/controllers/theme_init.rs (FLAG_LINE and its disabled variant).
const FLAG_LINE = "var inkTheme = 'enabled'; // @server-flag";
const DISABLED_FLAG_LINE = "var inkTheme = 'disabled'; // @server-flag";

const root = document.documentElement;
const originalMatchMedia = window.matchMedia;

function run(code: string = source) {
  // Classic script semantics: evaluated in the page's global scope, no module wrapper.
  new Function(code)();
}

function stubSystemDark(dark: boolean) {
  window.matchMedia = vi.fn((query: string) => ({
    matches: query === '(prefers-color-scheme: dark)' ? dark : false,
    media: query,
    onchange: null,
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
    addListener: vi.fn(),
    removeListener: vi.fn(),
    dispatchEvent: vi.fn(() => true),
  })) as unknown as typeof window.matchMedia;
}

function meta(name: string) {
  return document.head.querySelector(`meta[name="${name}"]`)?.getAttribute('content');
}

function expectPage(theme: 'light' | 'ink', inkTheme: 'enabled' | 'disabled') {
  expect(root.getAttribute('data-theme')).toBe(theme);
  expect(root.getAttribute('data-ink-theme')).toBe(inkTheme);
  expect(meta('color-scheme')).toBe(theme === 'ink' ? 'dark' : 'light');
  expect(meta('theme-color')).toBe(THEME_COLOR[theme]);
}

describe('theme-init.js (pre-render classic script)', () => {
  beforeEach(() => {
    root.removeAttribute('data-theme');
    root.removeAttribute('data-ink-theme');
    document.head.querySelectorAll('meta[name="color-scheme"], meta[name="theme-color"]').forEach((m) => m.remove());
    document.head.insertAdjacentHTML(
      'beforeend',
      '<meta name="theme-color" content="#ffffff" /><meta name="color-scheme" content="light" />',
    );
    window.localStorage.clear();
    stubSystemDark(false);
  });

  afterEach(() => {
    window.matchMedia = originalMatchMedia;
    vi.restoreAllMocks();
    window.localStorage.clear();
  });

  it('is an ES2017 classic script whose first statement is the server flag line', () => {
    expect(source.match(new RegExp(FLAG_LINE.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'g'))).toHaveLength(1);
    expect(source.match(/'enabled';/g)).toHaveLength(1);
    const body = source.slice(source.indexOf('(function () {') + '(function () {'.length).trimStart();
    expect(body.startsWith(FLAG_LINE)).toBe(true);
    expect(source).not.toMatch(/^\s*(import|export)\s/m);
    // No syntax newer than ES2017: optional chaining, nullish coalescing, optional catch binding, spread.
    expect(source).not.toMatch(/\?\.|\?\?|catch\s*\{|\.\.\./);
    expect(source).toContain("var THEME_COLOR = { light: '#ffffff', ink: '#111315' };");
  });

  it('applies a stored Ink choice and leaves no globals behind', () => {
    window.localStorage.setItem('fcaj:theme', 'ink');
    run();
    expectPage('ink', 'enabled');
    expect('inkTheme' in window).toBe(false);
    expect('THEME_COLOR' in window).toBe(false);
  });

  it('keeps an explicit Light choice on a dark OS', () => {
    window.localStorage.setItem('fcaj:theme', 'light');
    stubSystemDark(true);
    run();
    expectPage('light', 'enabled');
  });

  it('follows a dark OS for System', () => {
    window.localStorage.setItem('fcaj:theme', 'system');
    stubSystemDark(true);
    run();
    expectPage('ink', 'enabled');
  });

  it('follows a light OS for System and for a missing value', () => {
    run();
    expectPage('light', 'enabled');
    window.localStorage.setItem('fcaj:theme', 'system');
    run();
    expectPage('light', 'enabled');
  });

  it('treats an invalid stored value as System', () => {
    window.localStorage.setItem('fcaj:theme', 'dark');
    stubSystemDark(true);
    run();
    expectPage('ink', 'enabled');
    expect(window.localStorage.getItem('fcaj:theme')).toBe('dark');
  });

  it('falls back to System when localStorage throws', () => {
    stubSystemDark(true);
    const getter = vi.spyOn(window, 'localStorage', 'get').mockImplementation(() => {
      throw new DOMException('blocked', 'SecurityError');
    });
    expect(() => run()).not.toThrow();
    expect(getter).toHaveBeenCalled();
    expectPage('ink', 'enabled');
  });

  it('renders Light when matchMedia is missing', () => {
    window.localStorage.setItem('fcaj:theme', 'system');
    // @ts-expect-error jsdom and old engines: no matchMedia
    window.matchMedia = undefined;
    expect(() => run()).not.toThrow();
    expectPage('light', 'enabled');
  });

  it('forces Light and keeps the stored Ink choice when the server disables Ink', () => {
    window.localStorage.setItem('fcaj:theme', 'ink');
    stubSystemDark(true);
    run(source.replace(FLAG_LINE, DISABLED_FLAG_LINE));
    expectPage('light', 'disabled');
    expect(window.localStorage.getItem('fcaj:theme')).toBe('ink');
  });
});

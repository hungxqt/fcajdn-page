import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import tokensCss from '../styles/tokens.css?raw';
import globalCss from '../styles/global.css?raw';
import ticketsCss from '../components/tickets/tickets.css?raw';
import calendarCss from '../components/events/events-calendar.css?raw';
import indexHtml from '../../index.html?raw';
import { ThemeToggle } from '../components/layout/ThemeToggle';
import { ThemeProvider, useTheme } from './ThemeContext';
import {
  applyThemeToDom,
  readStoredTheme,
  THEME_STORAGE_KEY,
} from '../lib/themeInit';

function srgbToLuminance(hex: string): number {
  const clean = hex.replace('#', '');
  const r = parseInt(clean.slice(0, 2), 16) / 255;
  const g = parseInt(clean.slice(2, 4), 16) / 255;
  const b = parseInt(clean.slice(4, 6), 16) / 255;
  const lin = (c: number) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

function contrastRatio(hexA: string, hexB: string): number {
  const l1 = srgbToLuminance(hexA);
  const l2 = srgbToLuminance(hexB);
  const [hi, lo] = l1 > l2 ? [l1, l2] : [l2, l1];
  return (hi + 0.05) / (lo + 0.05);
}

function extractCssVar(block: string, varName: string): string {
  const match = block.match(new RegExp(`${varName}:\\s*([^;]+);`));
  expect(match, `Missing ${varName}`).toBeTruthy();
  return match![1].trim();
}

function ThemeConsumerProbe() {
  const { preference, resolvedTheme } = useTheme();
  return (
    <div>
      <span data-testid="pref">{preference}</span>
      <span data-testid="resolved">{resolvedTheme}</span>
      <ThemeToggle variant="drawer" />
    </div>
  );
}

describe('Theme & CSP-safe Monochromatic Dark Mode (Task 1)', () => {
  const originalMatchMedia = window.matchMedia;

  beforeEach(() => {
    window.localStorage.clear();
    document.documentElement.removeAttribute('data-theme');
    document.head.innerHTML = '<meta name="color-scheme" content="light dark" />';
  });

  afterEach(() => {
    window.matchMedia = originalMatchMedia;
    vi.restoreAllMocks();
  });

  it('defaults to system preference without data-theme and reads valid stored overrides', () => {
    expect(readStoredTheme()).toBe('system');
    applyThemeToDom('system');
    expect(document.documentElement.hasAttribute('data-theme')).toBe(false);
    expect(document.querySelector('meta[name="color-scheme"]')?.getAttribute('content')).toBe(
      'light dark',
    );

    window.localStorage.setItem(THEME_STORAGE_KEY, 'dark');
    expect(readStoredTheme()).toBe('dark');
    applyThemeToDom('dark');
    expect(document.documentElement.getAttribute('data-theme')).toBe('dark');
    expect(document.querySelector('meta[name="color-scheme"]')?.getAttribute('content')).toBe(
      'dark',
    );

    window.localStorage.setItem(THEME_STORAGE_KEY, 'invalid-value');
    expect(readStoredTheme()).toBe('system');
  });

  it('toggles system -> dark -> light -> system via ThemeProvider and reacts to matchMedia changes', async () => {
    let darkMatches = false;
    const listeners = new Set<(event: MediaQueryListEvent) => void>();

    window.matchMedia = vi.fn().mockImplementation((query: string) => ({
      matches: query === '(prefers-color-scheme: dark)' ? darkMatches : false,
      media: query,
      onchange: null,
      addEventListener: (_type: string, cb: (event: MediaQueryListEvent) => void) => {
        listeners.add(cb);
      },
      removeEventListener: (_type: string, cb: (event: MediaQueryListEvent) => void) => {
        listeners.delete(cb);
      },
      addListener: (cb: (event: MediaQueryListEvent) => void) => listeners.add(cb),
      removeListener: (cb: (event: MediaQueryListEvent) => void) => listeners.delete(cb),
      dispatchEvent: () => true,
    }));

    render(
      <ThemeProvider>
        <ThemeConsumerProbe />
      </ThemeProvider>,
    );

    expect(screen.getByTestId('pref').textContent).toBe('system');
    expect(screen.getByTestId('resolved').textContent).toBe('light');

    // OS switches to dark while preference === 'system'
    act(() => {
      darkMatches = true;
      for (const listener of listeners) {
        listener({ matches: true } as MediaQueryListEvent);
      }
    });
    expect(screen.getByTestId('resolved').textContent).toBe('dark');
    expect(document.documentElement.hasAttribute('data-theme')).toBe(false);

    // Explicit click -> light
    fireEvent.click(screen.getByRole('button', { name: 'Sáng' }));
    expect(screen.getByTestId('pref').textContent).toBe('light');
    expect(screen.getByTestId('resolved').textContent).toBe('light');
    expect(document.documentElement.getAttribute('data-theme')).toBe('light');
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe('light');

    // Explicit click -> dark
    fireEvent.click(screen.getByRole('button', { name: 'Tối' }));
    expect(screen.getByTestId('pref').textContent).toBe('dark');
    expect(screen.getByTestId('resolved').textContent).toBe('dark');
    expect(document.documentElement.getAttribute('data-theme')).toBe('dark');
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe('dark');

    // Back to system
    fireEvent.click(screen.getByRole('button', { name: 'Theo hệ thống' }));
    expect(screen.getByTestId('pref').textContent).toBe('system');
    expect(document.documentElement.hasAttribute('data-theme')).toBe(false);
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe('system');
  });

  it('keeps dark tokens strictly monochromatic (R===G===B), >=4.5:1 WCAG AA contrast, and preserves optical QR invariants', () => {
    expect(indexHtml).toContain('<meta name="color-scheme" content="light dark" />');
    expect(tokensCss).toContain(":root[data-theme='dark']");
    expect(tokensCss).toContain('@media (prefers-color-scheme: dark)');
    expect(tokensCss).toContain(":root:not([data-theme='light'])");

    const darkMatch = tokensCss.match(/:root\[data-theme='dark'\]\s*\{([\s\S]*?)\}/);
    expect(darkMatch).toBeTruthy();
    const darkBlock = darkMatch![1];

    const monoHexVars = [
      '--bg-canvas',
      '--bg-surface',
      '--bg-sidebar',
      '--bg-subtle',
      '--bg-hover',
      '--text-primary',
      '--text-secondary',
      '--text-muted',
      '--text-subtle',
      '--text-placeholder',
      '--text-inverse',
      '--border-hairline',
      '--border-strong',
      '--border-focus',
      '--btn-primary-bg',
      '--btn-primary-bg-hover',
      '--btn-primary-text',
      '--btn-secondary-bg',
      '--btn-secondary-bg-hover',
      '--btn-secondary-text',
    ];

    for (const v of monoHexVars) {
      const hex = extractCssVar(darkBlock, v);
      expect(hex).toMatch(/^#[0-9a-f]{6}$/i);
      expect(hex.slice(1, 3)).toBe(hex.slice(3, 5));
      expect(hex.slice(3, 5)).toBe(hex.slice(5, 7));
    }

    const bgSurface = extractCssVar(darkBlock, '--bg-surface');
    const bgSubtle = extractCssVar(darkBlock, '--bg-subtle');
    const textPrimary = extractCssVar(darkBlock, '--text-primary');
    const textMuted = extractCssVar(darkBlock, '--text-muted');
    const textSubtle = extractCssVar(darkBlock, '--text-subtle');
    const destructive = extractCssVar(darkBlock, '--destructive');
    const destructiveBg = extractCssVar(darkBlock, '--destructive-bg');
    const btnDestructiveBg = extractCssVar(darkBlock, '--btn-destructive-bg');
    const btnDestructiveText = extractCssVar(darkBlock, '--btn-destructive-text');

    expect(contrastRatio(textPrimary, bgSurface)).toBeGreaterThanOrEqual(4.5);
    expect(contrastRatio(textMuted, bgSurface)).toBeGreaterThanOrEqual(4.5);
    expect(contrastRatio(textSubtle, bgSurface)).toBeGreaterThanOrEqual(4.5);
    expect(contrastRatio(textSubtle, bgSubtle)).toBeGreaterThanOrEqual(4.5);
    expect(contrastRatio(destructive, destructiveBg)).toBeGreaterThanOrEqual(4.5);
    expect(contrastRatio(btnDestructiveText, btnDestructiveBg)).toBeGreaterThanOrEqual(4.5);

    // No undefined Wave 3 CSS custom properties or blue/slate hardcoded leftovers
    expect(globalCss).not.toMatch(/var\(--(?:accent|accent-contrast|border-subtle|radius-md|shadow-md)\b/);
    expect(globalCss).not.toContain('#2563eb');
    expect(calendarCss).not.toContain('#ffe4e6');

    // Optical QR containers keep pure #ffffff light background and only-light color-scheme
    expect(ticketsCss).toMatch(/\.ticket-qr-frame\s*\{[^}]*color-scheme:\s*only light;/s);
    expect(ticketsCss).toMatch(/\.ticket-qr-frame\s*\{[^}]*background:\s*#ffffff;/s);
    expect(globalCss).toMatch(/\.mfa-qr-frame\s*\{[^}]*color-scheme:\s*only light;/s);
    expect(globalCss).toMatch(/\.mfa-qr-frame\s*\{[^}]*background:\s*#ffffff;/s);
  });
});

/// <reference types="vite/client" />
import { describe, expect, it } from 'vitest';
import tokensJsonRaw from '../../../../docs/UI_DESIGN/tokens.json?raw';
import tailwindCss from '../tailwind.css?raw';
import tokensCss from '../tokens.css?raw';
import themesCss from '../themes.generated.css?raw';
import paletteTs from '../../lib/theme/palette.generated.ts?raw';
import themeInitJs from '../../theme/theme-init.js?raw';
import {
  collectThemeTokens,
  generateAll,
  normalizeValue,
  replaceRegion,
  type ThemeToken,
} from './generateThemeTokens';

const lf = (text: string) => text.replace(/\r\n/g, '\n');
const tokensJson: unknown = JSON.parse(tokensJsonRaw);
const tokens = collectThemeTokens(tokensJson);
const byVar = new Map<string, ThemeToken>(tokens.map((t) => [t.cssVar, t]));

/*
 * Frozen Light literals from frontend/src/styles/tokens.css at bc5d51df, before the
 * generator existed (colors, shadows and glass). Light must not drift.
 */
const FROZEN_LIGHT: Record<string, string> = {
  '--color-surface-base': '#ffffff',
  '--color-surface-muted': '#f5f5f5',
  '--color-surface-hover': '#ebebeb',
  '--color-surface-inverse': '#000000',
  '--color-text-strong': '#0a0a0a',
  '--color-text-default': '#171717',
  '--color-text-muted': '#525252',
  '--color-text-subtle': '#737373',
  '--color-text-inverse': '#ffffff',
  '--color-border-hairline': '#e5e5e5',
  '--color-border-default': '#d4d4d4',
  '--color-border-focus': '#000000',
  '--color-action-primary': '#171717',
  '--color-action-primary-hover': '#0a0a0a',
  '--color-action-secondary': '#f5f5f5',
  '--color-action-secondary-hover': '#e5e5e5',
  '--color-status-error-ring': '#fb2c36',
  '--color-status-error-text': '#c10007',
  '--color-status-error-hover': '#9f0712',
  '--color-status-error-surface': '#fef2f2',
  '--color-status-error-border': '#fecaca',
  '--color-status-success-text': '#008236',
  '--color-status-success-surface': '#f0fdf4',
  '--color-status-success-border': '#b9f8cf',
  '--color-status-warning-text': '#a65f00',
  '--color-status-warning-surface': '#fffbeb',
  '--color-status-warning-border': '#fee685',
  '--color-status-info-text': '#1447e6',
  '--color-status-info-surface': '#eff6ff',
  '--color-status-info-border': '#bedbff',
  '--color-status-done-text': '#314158',
  '--color-status-done-surface': '#f1f5f9',
  '--color-status-done-border': '#cad5e2',
  '--color-format-in-person-text': '#1447e6',
  '--color-format-in-person-surface': '#eff6ff',
  '--color-format-in-person-border': '#bedbff',
  '--color-format-online-text': '#7008e7',
  '--color-format-online-surface': '#f5f3ff',
  '--color-format-online-border': '#ddd6ff',
  '--color-format-hybrid-text': '#00786f',
  '--color-format-hybrid-surface': '#f0fdfa',
  '--color-format-hybrid-border': '#96f7e4',
  '--color-text-past': '#737373',
  '--shadow-ring': 'inset 0 0 0 1px #d4d4d4',
  '--shadow-ring-error': 'inset 0 0 0 1px #fb2c36',
  '--shadow-focus': '0 0 0 2px #000000',
  '--shadow-focus-inverse': '0 0 0 2px #ffffff',
  '--shadow-card': '0 0 0 1px #e5e5e5, 0 1px 2px rgba(0, 0, 0, 0.06)',
  '--shadow-overlay': '0 12px 32px rgba(0, 0, 0, 0.12)',
  '--color-glass-bg': 'rgba(255, 255, 255, 0.8)',
  '--color-glass-bg-strong': 'rgba(255, 255, 255, 0.9)',
  '--color-glass-fallback': 'rgba(255, 255, 255, 0.95)',
  '--color-glass-border': 'rgba(0, 0, 0, 0.06)',
  '--color-glass-scrim': 'rgba(0, 0, 0, 0.4)',
  '--color-glass-dark-bg': 'rgba(0, 0, 0, 0.62)',
  '--color-glass-dark-fallback': '#0a0a0a',
  '--color-glass-dark-border': 'rgba(255, 255, 255, 0.12)',
  '--color-glass-dark-text': '#ffffff',
};

/** Tokens added with the theme work; every other token must be in FROZEN_LIGHT. */
const NEW_TOKENS: Record<string, string> = {
  '--color-chart-series-2': '#0f766e',
  '--color-paper-qr-foreground': '#000000',
  '--color-paper-qr-background': '#ffffff',
  '--color-honor-gold': '#8A6300',
  '--color-honor-silver': '#5F6670',
  '--color-honor-bronze': '#8F4F1F',
};

/** Theme-independent tokens (no Ink value by design). */
const THEME_INDEPENDENT = [
  '--color-glass-dark-bg',
  '--color-glass-dark-fallback',
  '--color-glass-dark-border',
  '--color-glass-dark-text',
  '--shadow-focus-inverse',
  '--color-paper-qr-foreground',
  '--color-paper-qr-background',
];

function luminance(hex: string): number {
  const clean = hex.replace('#', '');
  expect(clean, `expected #rrggbb, got ${hex}`).toMatch(/^[0-9a-fA-F]{6}$/);
  const channel = (offset: number) => {
    const c = parseInt(clean.slice(offset, offset + 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(0) + 0.7152 * channel(2) + 0.0722 * channel(4);
}

function contrastRatio(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

function ink(cssVar: string): string {
  const value = byVar.get(cssVar)?.ink;
  expect(value, `${cssVar} has no Ink value`).toBeDefined();
  return value as string;
}

function block(css: string, opener: string): string {
  const start = css.indexOf(opener);
  expect(start, `missing block ${opener}`).toBeGreaterThan(-1);
  const end = css.indexOf('}', start);
  return css.slice(start + opener.length, end);
}

describe('theme token generator', () => {
  it('(a) committed outputs match tokens.json', () => {
    const outputs = generateAll(tokensJson, { tailwindCss, themeInitJs });
    expect(lf(themesCss), 'themes.generated.css is stale: run npm run tokens').toBe(outputs.themesCss);
    expect(lf(paletteTs), 'palette.generated.ts is stale: run npm run tokens').toBe(outputs.paletteTs);
    expect(lf(tailwindCss), 'tailwind.css region is stale: run npm run tokens').toBe(outputs.tailwindCss);
    expect(lf(themeInitJs), 'theme-init.js region is stale: run npm run tokens').toBe(outputs.themeInitJs);
  });

  it('(b) every Light value equals the pre-theme literal', () => {
    const expected = { ...FROZEN_LIGHT, ...NEW_TOKENS };
    const actual = Object.fromEntries(tokens.map((t) => [t.cssVar, t.light]));
    expect(Object.keys(actual).sort()).toEqual(Object.keys(expected).sort());
    for (const [cssVar, literal] of Object.entries(expected)) {
      expect(normalizeValue(actual[cssVar]), cssVar).toBe(normalizeValue(literal));
    }
  });

  it('(c) Ink text pairs meet WCAG 2.2 AA (4.5:1)', () => {
    const base = ink('--color-surface-base');
    const muted = ink('--color-surface-muted');
    const hover = ink('--color-surface-hover');
    const pairs: Array<[string, string, string]> = [];
    for (const text of ['strong', 'default', 'muted', 'subtle']) {
      pairs.push([`text-${text} on base`, ink(`--color-text-${text}`), base]);
      pairs.push([`text-${text} on muted`, ink(`--color-text-${text}`), muted]);
    }
    pairs.push(['text-muted on hover', ink('--color-text-muted'), hover]);
    pairs.push(['text-inverse on action-primary', ink('--color-text-inverse'), ink('--color-action-primary')]);
    pairs.push([
      'text-inverse on action-primary-hover',
      ink('--color-text-inverse'),
      ink('--color-action-primary-hover'),
    ]);
    pairs.push(['text-inverse on error-text (destructive)', ink('--color-text-inverse'), ink('--color-status-error-text')]);
    const families = [
      '--color-status-success',
      '--color-status-warning',
      '--color-status-info',
      '--color-status-done',
      '--color-format-in-person',
      '--color-format-online',
      '--color-format-hybrid',
    ];
    for (const family of families) {
      pairs.push([`${family}-text on its surface`, ink(`${family}-text`), ink(`${family}-surface`)]);
      pairs.push([`${family}-text on base`, ink(`${family}-text`), base]);
    }
    pairs.push(['error-text on error-surface', ink('--color-status-error-text'), ink('--color-status-error-surface')]);
    pairs.push(['error-text on base', ink('--color-status-error-text'), base]);
    pairs.push(['text-past on base', ink('--color-text-past'), base]);
    for (const [label, fg, bg] of pairs) {
      expect(contrastRatio(fg, bg), label).toBeGreaterThanOrEqual(4.5);
    }
  });

  it('(c) Ink non-text indicators meet 3:1', () => {
    const base = ink('--color-surface-base');
    const pairs: Array<[string, string, string]> = [
      ['error-ring on base', ink('--color-status-error-ring'), base],
      ['border-focus ring on base', ink('--color-border-focus'), base],
      ['chart series-2 on base', ink('--color-chart-series-2'), base],
    ];
    for (const [label, fg, bg] of pairs) {
      expect(contrastRatio(fg, bg), label).toBeGreaterThanOrEqual(3);
    }
    // The Ink focus shadow keeps a canvas-colored gap inside the white ring.
    expect(ink('--shadow-focus')).toContain(base);
    expect(ink('--shadow-focus')).toContain(ink('--color-border-focus'));
  });

  it('(d) every themed token is pinned to Light in the paper/stage and print blocks', () => {
    const themedTokens = tokens.filter((t) => t.ink !== undefined);
    const independent = tokens.filter((t) => t.ink === undefined).map((t) => t.cssVar);
    expect(independent.sort()).toEqual([...THEME_INDEPENDENT].sort());

    const css = lf(themesCss);
    const inkBlock = block(css, ":root[data-theme='ink'] {");
    const scopeBlock = block(css, '.theme-paper, .theme-stage {');
    const printBlock = block(css.slice(css.indexOf('@media print {')), ":root[data-theme='ink'] {");
    for (const token of themedTokens) {
      expect(inkBlock, token.cssVar).toContain(`${token.cssVar}: ${token.ink};`);
      expect(scopeBlock, token.cssVar).toContain(`${token.cssVar}: ${token.light};`);
      expect(printBlock, token.cssVar).toContain(`${token.cssVar}: ${token.light};`);
    }
    for (const cssVar of THEME_INDEPENDENT) {
      expect(inkBlock).not.toContain(`${cssVar}:`);
    }
  });

  it('honor colors meet 4.5:1 on base, muted and hover in Light and Ink', () => {
    const light = (cssVar: string) => {
      const value = byVar.get(cssVar)?.light;
      expect(value, `${cssVar} has no Light value`).toBeDefined();
      return value as string;
    };
    for (const honor of ['gold', 'silver', 'bronze']) {
      const cssVar = `--color-honor-${honor}`;
      for (const surface of ['base', 'muted', 'hover']) {
        const bg = `--color-surface-${surface}`;
        expect(contrastRatio(light(cssVar), light(bg)), `Light ${honor} on ${surface}`).toBeGreaterThanOrEqual(4.5);
        expect(contrastRatio(ink(cssVar), ink(bg)), `Ink ${honor} on ${surface}`).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  it('hand-written motion variables exist in tokens.css and tailwind.css and match tokens.json', () => {
    const motion = (tokensJson as { motion: Record<string, { $value: string; $type: string }> }).motion;
    for (const name of ['instant', 'stagger', 'counter']) {
      const token = motion[name];
      expect(token, `motion.${name} in tokens.json`).toBeDefined();
      expect(token.$type).toBe('duration');
      const declaration = `--motion-${name}: ${token.$value};`;
      expect(lf(tokensCss), `tokens.css ${declaration}`).toContain(declaration);
      expect(block(lf(tailwindCss), '@theme {'), `tailwind.css @theme ${declaration}`).toContain(declaration);
    }
    expect(motion.stagger.$value).toBe('60ms');
    expect(motion.counter.$value).toBe('600ms');
  });

  it('normalizes rgba spelling', () => {
    expect(normalizeValue('rgba(255,255,255,0.80)')).toBe('rgba(255, 255, 255, 0.8)');
    expect(normalizeValue('0 1px 2px rgba(0,0,0,0.06)')).toBe('0 1px 2px rgba(0, 0, 0, 0.06)');
  });

  it('replaceRegion keeps marker indentation and rejects missing markers', () => {
    const source = 'a {\n  /* s */\n  old;\n  /* e */\n}\n';
    expect(replaceRegion(source, '/* s */', '/* e */', 'x;\ny;')).toBe('a {\n  /* s */\n  x;\n  y;\n  /* e */\n}\n');
    expect(() => replaceRegion('nothing', '/* s */', '/* e */', 'x;')).toThrow(/not found/);
  });
});

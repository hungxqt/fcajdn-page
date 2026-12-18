/// <reference types="vite/client" />
import { describe, expect, it } from 'vitest';
import tokensCss from '../tokens.css?raw';
import tailwindCss from '../tailwind.css?raw';
import themesCss from '../themes.generated.css?raw';

const SCOPES = ':root, .theme-paper, .theme-stage {';

describe('theme scopes', () => {
  it('redeclares the Layer 2 aliases on the paper and stage scopes', () => {
    expect(tokensCss).toContain(SCOPES);
    const aliases = tokensCss.slice(tokensCss.indexOf(SCOPES));
    expect(aliases).toContain('--bg-surface: var(--color-surface-base);');
    expect(aliases).toContain('--btn-primary-text: var(--color-text-inverse);');
  });

  it('redeclares the shadcn aliases on the paper and stage scopes', () => {
    expect(tailwindCss).toContain(SCOPES);
    const aliases = tailwindCss.slice(tailwindCss.indexOf(SCOPES));
    expect(aliases).toContain('--background: var(--color-surface-base);');
  });

  it('keeps raw color literals out of tokens.css', () => {
    expect(tokensCss).not.toMatch(/--(color|shadow)-[a-z0-9-]+:/);
  });

  it('declares color-scheme: dark only inside the Ink block', () => {
    const css = themesCss.replace(/\r\n/g, '\n');
    expect(css.match(/color-scheme: dark/g)).toHaveLength(1);
    const inkStart = css.indexOf(":root[data-theme='ink'] {");
    const inkBlock = css.slice(inkStart, css.indexOf('}', inkStart));
    expect(inkBlock).toContain('color-scheme: dark;');
    expect(css).toContain('.theme-paper, .theme-stage {');
    expect(css).toMatch(/@media print \{\n {2}:root\[data-theme='ink'\] \{\n {4}color-scheme: light;/);
  });

  it('makes the shadow utilities read the per-theme --shadow-* variables', () => {
    // Tailwind inlines literal shadow values into shadow-* utilities; the reference block makes
    // them use var(--shadow-*) so Ink, paper and stage values apply.
    const css = tailwindCss.replace(/\r\n/g, '\n');
    const start = css.indexOf('@theme inline reference {');
    expect(start).toBeGreaterThan(-1);
    const block = css.slice(start, css.indexOf('}', start));
    const shadows = [...themesCss.matchAll(/^ {2}(--shadow-[a-z-]+):/gm)].map((match) => match[1]);
    expect(shadows.length).toBeGreaterThan(0);
    for (const name of new Set(shadows)) expect(block, name).toContain(`${name}: var(${name});`);
  });
});

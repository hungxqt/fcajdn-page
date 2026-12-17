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
});

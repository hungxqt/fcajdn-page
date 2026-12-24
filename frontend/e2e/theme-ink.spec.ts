import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { expect, test, type Page, type TestInfo } from '@playwright/test';
import { PNG } from 'pngjs';
import { THEME_COLOR } from '../src/lib/theme/palette.generated';
import {
  BASE_URL,
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  apiApplyAndApproveMember,
  apiCreateAndPublishEvent,
  apiLogin,
  apiRegisterAndVerify,
  assertCleanPage,
  attachCspAndErrorGuards,
  loginViaUi,
  uniqueEmail,
} from './helpers';
import { INK_SWITCH, apiFeatureSwitch, apiSetFeatureSwitch } from './contributions-helpers';
import { decodeQrPng } from './qr-decode';

interface FirstFrame {
  theme: string | null;
  inkTheme: string | null;
  scheme: string;
  bg: string;
}

declare global {
  interface Window {
    __inkAnimations?: Animation[];
    __firstFrame?: FirstFrame;
    __vtCalls?: number;
    __transitionAttrSeen?: boolean;
  }
}

type Theme = keyof typeof THEME_COLOR;
interface Point {
  x: number;
  y: number;
}

/** Ink-spread frames and the contrast report. The default sits in the git-ignored test-results folder. */
const EVIDENCE_DIR = path.resolve(process.env.THEME_EVIDENCE_DIR ?? path.join(import.meta.dirname, '../test-results/theme-ink/ink-spread'));
/** CSP header, first-frame probe and QR decode log of the behaviour checks. */
const REPORT_DIR = path.resolve(process.env.THEME_REPORT_DIR ?? path.join(import.meta.dirname, '../test-results/theme-ink/e2e'));
/** Must equal the backend's STORAGE_PUBLIC_ORIGIN; the default is the one in config/development.yaml. */
const STORAGE_PUBLIC_ORIGIN = process.env.STORAGE_PUBLIC_ORIGIN ?? 'http://localhost:9000';
/** The page background (`--bg-canvas`, surface.muted) in each theme. */
const BODY_BG = { ink: 'rgb(27, 30, 33)', light: 'rgb(245, 245, 245)' } as const;
/** surface.base in Light: the paper of the certificate sheet. */
const LIGHT_CANVAS = 'rgb(255, 255, 255)';
const RAY_COUNT = 16;
/** A pixel must change at least this much in luminance between the themes to carry mask information. */
const MIN_LUMA_SPAN = 40;
const COLOR_TOLERANCE = 6;
/** Blank space below the empty event list at 1440x900, away from every hover target. */
const PARKED_POINTER = { x: 720, y: 680 };

function hexToRgb(hex: string): [number, number, number] {
  const value = Number.parseInt(hex.slice(1), 16);
  return [(value >> 16) & 255, (value >> 8) & 255, value & 255];
}

function luma(png: PNG, x: number, y: number): number {
  const i = (png.width * y + x) << 2;
  return 0.2126 * png.data[i] + 0.7152 * png.data[i + 1] + 0.0722 * png.data[i + 2];
}

function rgbAt(png: PNG, x: number, y: number): [number, number, number] {
  const i = (png.width * y + x) << 2;
  return [png.data[i], png.data[i + 1], png.data[i + 2]];
}

function maxChannelDelta(a: [number, number, number], b: [number, number, number]): number {
  return Math.max(Math.abs(a[0] - b[0]), Math.abs(a[1] - b[1]), Math.abs(a[2] - b[2]));
}

/** Largest channel difference over a 10px disc between `frame` and a reference image or color. */
function discDelta(frame: PNG, center: Point, reference: PNG | [number, number, number]): number {
  let worst = 0;
  for (let dy = -5; dy <= 5; dy += 1) {
    for (let dx = -5; dx <= 5; dx += 1) {
      if (dx * dx + dy * dy > 25) continue;
      const x = Math.round(center.x + dx);
      const y = Math.round(center.y + dy);
      const expected = Array.isArray(reference) ? reference : rgbAt(reference, x, y);
      worst = Math.max(worst, maxChannelDelta(rgbAt(frame, x, y), expected));
    }
  }
  return worst;
}

interface RayResult {
  angle: number;
  /** Distance where the new theme drops below 50% coverage, or null when it stays above until the viewport edge. */
  front: number | null;
  /** Length of the band with intermediate coverage (5% to 95%) around the front. */
  ramp: number | null;
}

/**
 * Coverage of the new theme along 16 rays fanned over the half-plane below the origin. The frame
 * is `old + alpha * (new - old)`, so alpha is recovered per pixel from the before and after shots,
 * whatever page content sits under the ray. Pixels that look the same in both themes are skipped.
 */
function analyseFrame(frame: PNG, before: PNG, after: PNG, origin: Point): RayResult[] {
  const rays: RayResult[] = [];
  for (let k = 0; k < RAY_COUNT; k += 1) {
    const angle = ((k + 0.5) * Math.PI) / RAY_COUNT;
    const dx = Math.cos(angle);
    const dy = Math.sin(angle);
    const samples: Array<{ t: number; alpha: number }> = [];
    for (let t = 0; ; t += 1) {
      const x = Math.round(origin.x + dx * t);
      const y = Math.round(origin.y + dy * t);
      if (x < 0 || y < 0 || x >= frame.width || y >= frame.height) break;
      const oldL = luma(before, x, y);
      const newL = luma(after, x, y);
      if (Math.abs(newL - oldL) < MIN_LUMA_SPAN) continue;
      samples.push({ t, alpha: (luma(frame, x, y) - oldL) / (newL - oldL) });
    }
    const frontIndex = samples.findIndex((sample) => sample.alpha < 0.5);
    if (frontIndex <= 0) {
      rays.push({ angle, front: null, ramp: null });
      continue;
    }
    let inner = frontIndex;
    while (inner > 0 && samples[inner - 1].alpha < 0.95) inner -= 1;
    let outer = frontIndex;
    while (outer < samples.length - 1 && samples[outer].alpha > 0.05) outer += 1;
    rays.push({
      angle,
      front: samples[frontIndex].t,
      ramp: samples[outer].t - (inner > 0 ? samples[inner - 1].t : samples[0].t),
    });
  }
  return rays;
}

function meanAndCv(values: number[]): { mean: number; cv: number } {
  const mean = values.reduce((sum, value) => sum + value, 0) / values.length;
  const variance = values.reduce((sum, value) => sum + (value - mean) ** 2, 0) / values.length;
  return { mean, cv: Math.sqrt(variance) / mean };
}

async function saveFrame(testInfo: TestInfo, name: string, buffer: Buffer): Promise<void> {
  mkdirSync(EVIDENCE_DIR, { recursive: true });
  writeFileSync(path.join(EVIDENCE_DIR, name), buffer);
  await testInfo.attach(name, { body: buffer, contentType: 'image/png' });
}

async function screenshot(page: Page): Promise<Buffer> {
  // caret: 'initial' keeps Playwright from injecting a style tag (the CSP would report it).
  return page.screenshot({ caret: 'initial' });
}

interface ContrastFailure {
  text: string;
  ratio: number;
  min: number;
  fg: string;
  bg: string;
  fontSize: number;
  fontWeight: number;
  element: string;
}

interface ContrastAudit {
  theme: string | undefined;
  checked: number;
  /** Text over an image or gradient: the background cannot be computed from the DOM. */
  skippedUnknownBackground: number;
  failures: ContrastFailure[];
}

/**
 * Runs in the page. Checks every visible text node (and input values and placeholders) against the
 * nearest opaque background of its ancestors, compositing translucent layers, with the WCAG 2.2 AA
 * thresholds: 4.5:1, or 3:1 for large text (at least 24px, or 18.66px bold). Text of disabled
 * controls is exempt (WCAG 1.4.3 inactive components).
 */
function auditTextContrast(): ContrastAudit {
  const canvas = document.createElement('canvas');
  canvas.width = 1;
  canvas.height = 1;
  const ctx = canvas.getContext('2d', { willReadFrequently: true })!;
  type Rgba = { r: number; g: number; b: number; a: number };
  const cache = new Map<string, Rgba>();
  // Painting one pixel resolves any CSS color syntax (oklab, color-mix, ...) to sRGB.
  const toRgba = (color: string): Rgba => {
    const hit = cache.get(color);
    if (hit) return hit;
    ctx.clearRect(0, 0, 1, 1);
    ctx.fillStyle = '#000';
    ctx.fillStyle = color;
    ctx.fillRect(0, 0, 1, 1);
    const [r, g, b, a] = ctx.getImageData(0, 0, 1, 1).data;
    const value = { r, g, b, a: a / 255 };
    cache.set(color, value);
    return value;
  };
  const channel = (c: number) => {
    const v = c / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  const luminance = (c: Rgba) => 0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b);
  const ratio = (a: Rgba, b: Rgba) => {
    const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
    return (hi + 0.05) / (lo + 0.05);
  };
  const over = (top: Rgba, bottom: Rgba): Rgba => ({
    r: top.r * top.a + bottom.r * (1 - top.a),
    g: top.g * top.a + bottom.g * (1 - top.a),
    b: top.b * top.a + bottom.b * (1 - top.a),
    a: 1,
  });
  const hex = (c: Rgba) => `#${[c.r, c.g, c.b].map((v) => Math.round(v).toString(16).padStart(2, '0')).join('')}`;
  const describe = (el: Element) => {
    const own = (node: Element) => {
      const classes = typeof node.className === 'string' ? node.className.trim().split(/\s+/).filter(Boolean).slice(0, 3) : [];
      return node.tagName.toLowerCase() + (node.id ? `#${node.id}` : '') + (classes.length ? `.${classes.join('.')}` : '');
    };
    return el.parentElement ? `${own(el.parentElement)} > ${own(el)}` : own(el);
  };
  const rootBackground = toRgba(getComputedStyle(document.documentElement).backgroundColor);
  const canvasColor = rootBackground.a > 0 ? rootBackground : toRgba(getComputedStyle(document.body).backgroundColor);
  const backgroundOf = (el: Element): Rgba | null => {
    const layers: Rgba[] = [];
    for (let node: Element | null = el; node; node = node.parentElement) {
      const style = getComputedStyle(node);
      if (style.backgroundImage !== 'none' || ['IMG', 'VIDEO', 'CANVAS', 'PICTURE'].includes(node.tagName)) return null;
      const layer = toRgba(style.backgroundColor);
      if (layer.a > 0) {
        layers.push(layer);
        if (layer.a >= 0.999) break;
      }
    }
    return layers.reduceRight((below, layer) => over(layer, below), canvasColor);
  };
  const opacityOf = (el: Element) => {
    let value = 1;
    for (let node: Element | null = el; node; node = node.parentElement) value *= Number(getComputedStyle(node).opacity);
    return value;
  };
  const audit: ContrastAudit = { theme: document.documentElement.dataset.theme, checked: 0, skippedUnknownBackground: 0, failures: [] };
  const check = (el: Element, text: string, color: string) => {
    const style = getComputedStyle(el);
    const rect = el.getBoundingClientRect();
    if (style.display === 'none' || style.visibility !== 'visible' || rect.width < 2 || rect.height < 2) return;
    if (el.closest('svg') || el.closest(':disabled, [aria-disabled="true"]')) return;
    const background = backgroundOf(el);
    if (!background) {
      audit.skippedUnknownBackground += 1;
      return;
    }
    const foreground = toRgba(color);
    const shown = over({ ...foreground, a: foreground.a * opacityOf(el) }, background);
    const value = ratio(shown, background);
    const fontSize = parseFloat(style.fontSize);
    const fontWeight = Number(style.fontWeight) || 400;
    const min = fontSize >= 24 || (fontSize >= 18.66 && fontWeight >= 700) ? 3 : 4.5;
    audit.checked += 1;
    if (value + 1e-6 < min) {
      audit.failures.push({
        text: text.trim().replace(/\s+/g, ' ').slice(0, 60),
        ratio: Number(value.toFixed(2)),
        min,
        fg: hex(shown),
        bg: hex(background),
        fontSize,
        fontWeight,
        element: describe(el),
      });
    }
  };
  const seen = new Set<Element>();
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, {
    acceptNode: (node) => (node.nodeValue?.trim() ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT),
  });
  while (walker.nextNode()) {
    const el = walker.currentNode.parentElement;
    if (!el || seen.has(el) || ['SCRIPT', 'STYLE', 'NOSCRIPT', 'OPTION'].includes(el.tagName)) continue;
    seen.add(el);
    check(el, walker.currentNode.nodeValue ?? '', getComputedStyle(el).color);
  }
  const fields = document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>(
    'input:not([type=hidden]):not([type=checkbox]):not([type=radio]):not([type=range]):not([type=color]):not([type=file]), textarea',
  );
  for (const field of fields) {
    if (field.value) check(field, field.value, getComputedStyle(field).color);
    else if (field.placeholder) check(field, field.placeholder, getComputedStyle(field, '::placeholder').color);
  }
  return audit;
}

interface FocusProbe {
  element: string;
  focusVisible: boolean;
  outline: string;
  boxShadow: string;
  visible: boolean;
  /** Best contrast of a ring color (outline or shadow layer) against the background behind the element. */
  ringContrast: number;
}

/**
 * Runs in the page: is there a visible outline or box-shadow on the focused element, and does the
 * ring reach 3:1 against what is behind the element (WCAG 2.4.7 and 1.4.11)?
 */
function probeFocusRing(): FocusProbe | null {
  const el = document.activeElement;
  if (!el || el === document.body || el === document.documentElement) return null;
  const canvas = document.createElement('canvas');
  canvas.width = 1;
  canvas.height = 1;
  const ctx = canvas.getContext('2d', { willReadFrequently: true })!;
  type Rgba = { r: number; g: number; b: number; a: number };
  const toRgba = (color: string): Rgba => {
    ctx.clearRect(0, 0, 1, 1);
    ctx.fillStyle = '#000';
    ctx.fillStyle = color;
    ctx.fillRect(0, 0, 1, 1);
    const [r, g, b, a] = ctx.getImageData(0, 0, 1, 1).data;
    return { r, g, b, a: a / 255 };
  };
  const over = (top: Rgba, bottom: Rgba): Rgba => ({
    r: top.r * top.a + bottom.r * (1 - top.a),
    g: top.g * top.a + bottom.g * (1 - top.a),
    b: top.b * top.a + bottom.b * (1 - top.a),
    a: 1,
  });
  const channel = (c: number) => {
    const v = c / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  const luminance = (c: Rgba) => 0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b);
  const ratio = (a: Rgba, b: Rgba) => {
    const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
    return (hi + 0.05) / (lo + 0.05);
  };
  // The ring is drawn outside the element, over its parent's background.
  const layers: Rgba[] = [];
  for (let node = el.parentElement; node; node = node.parentElement) {
    const layer = toRgba(getComputedStyle(node).backgroundColor);
    if (layer.a > 0) {
      layers.push(layer);
      if (layer.a >= 0.999) break;
    }
  }
  const page = toRgba(getComputedStyle(document.documentElement).backgroundColor);
  const behind = layers.reduceRight((below, layer) => over(layer, below), page.a > 0 ? page : toRgba('#ffffff'));

  const style = getComputedStyle(el);
  const rings: Rgba[] = [];
  if (style.outlineStyle !== 'none' && parseFloat(style.outlineWidth) > 0) rings.push(toRgba(style.outlineColor));
  // A shadow layer counts when its color is not transparent and it has a spread, blur or offset.
  const shadowLayers = style.boxShadow === 'none' ? [] : style.boxShadow.split(/,(?![^(]*\))/);
  for (const layer of shadowLayers) {
    const color = layer.match(/rgba?\([^)]*\)|#[0-9a-f]{3,8}/i)?.[0];
    if (!color) continue;
    const lengths = (layer.replace(color, '').match(/-?[\d.]+px/g) ?? []).map((v) => Math.abs(parseFloat(v)));
    const rgba = toRgba(color);
    if (rgba.a > 0 && lengths.some((v) => v > 0)) rings.push(rgba);
  }
  const classes = typeof (el as HTMLElement).className === 'string' ? (el as HTMLElement).className.split(/\s+/).slice(0, 3).join('.') : '';
  return {
    element: `${el.tagName.toLowerCase()}${classes ? `.${classes}` : ''} "${(el.textContent ?? el.getAttribute('aria-label') ?? '').trim().slice(0, 30)}"`,
    focusVisible: el.matches(':focus-visible'),
    outline: `${style.outlineStyle} ${style.outlineWidth} ${style.outlineColor}`,
    boxShadow: style.boxShadow,
    visible: rings.length > 0,
    ringContrast: Number(Math.max(0, ...rings.map((ring) => ratio(over(ring, behind), behind))).toFixed(2)),
  };
}

async function auditInkPage(page: Page, label: string, testInfo: TestInfo): Promise<{ contrast: ContrastAudit; focus: FocusProbe[] }> {
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'ink');
  await page.waitForLoadState('networkidle');
  await page.evaluate(() => document.fonts.ready.then(() => undefined));
  await page
    .waitForFunction(() => document.querySelectorAll('.spin, [aria-busy="true"]').length === 0, null, { timeout: 10_000 })
    .catch(() => undefined);

  const contrast = await page.evaluate(auditTextContrast);
  expect(contrast.theme, `${label}: theme`).toBe('ink');
  expect(contrast.checked, `${label}: text nodes checked`).toBeGreaterThan(5);

  await page.mouse.move(1, 1);
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  const focus: FocusProbe[] = [];
  for (let i = 0; i < 15; i += 1) {
    await page.keyboard.press('Tab');
    const probe = await page.evaluate(probeFocusRing);
    if (probe) focus.push(probe);
  }
  await testInfo.attach(`contrast-${label.replace(/[^a-z0-9]+/gi, '-')}.json`, {
    body: JSON.stringify({ contrast, focus }, null, 2),
    contentType: 'application/json',
  });

  expect(contrast.failures, `${label}: text below WCAG 2.2 AA in Ink`).toEqual([]);
  expect(focus.length, `${label}: focusable elements reached by Tab`).toBeGreaterThan(0);
  const missing = focus.filter((probe) => !probe.focusVisible || !probe.visible);
  expect(missing, `${label}: focused elements without a visible focus-visible ring`).toEqual([]);
  const faint = focus.filter((probe) => probe.ringContrast < 3);
  expect(faint, `${label}: focus rings below 3:1 against their background`).toEqual([]);
  return { contrast, focus };
}

function writeReport(name: string, body: string, append = false): void {
  mkdirSync(REPORT_DIR, { recursive: true });
  (append ? appendFileSync : writeFileSync)(path.join(REPORT_DIR, name), body);
}

/** The CSP of config/production.yaml with the storage origin template filled in, as directive -> sorted sources. */
function productionCsp(): Record<string, string[]> {
  const yaml = readFileSync(path.join(import.meta.dirname, '../../config/production.yaml'), 'utf8');
  const raw = yaml.match(/^\s*Content-Security-Policy:\s*"(.*)"\s*$/m)?.[1];
  expect(raw, 'Content-Security-Policy in config/production.yaml').toBeTruthy();
  return parseCsp(raw!.replace(/<%=\s*get_env\(name="STORAGE_PUBLIC_ORIGIN"\)\s*%>/, STORAGE_PUBLIC_ORIGIN));
}

function parseCsp(value: string): Record<string, string[]> {
  return Object.fromEntries(
    value
      .split(';')
      .map((directive) => directive.trim())
      .filter(Boolean)
      .map((directive) => {
        const [name, ...sources] = directive.split(/\s+/);
        return [name.toLowerCase(), sources.sort()];
      }),
  );
}

/** Records the theme, color-scheme and body background at the first animation frame of every document. */
async function probeFirstFrame(page: Page): Promise<void> {
  await page.addInitScript(() => {
    requestAnimationFrame(() => {
      const root = document.documentElement;
      window.__firstFrame = {
        theme: root.dataset.theme ?? null,
        inkTheme: root.dataset.inkTheme ?? null,
        scheme: getComputedStyle(root).colorScheme,
        bg: getComputedStyle(document.body ?? root).backgroundColor,
      };
    });
  });
}

async function readFirstFrame(page: Page): Promise<FirstFrame> {
  await page.waitForFunction(() => window.__firstFrame !== undefined);
  return page.evaluate(() => window.__firstFrame as FirstFrame);
}

/** Counts startViewTransition calls and notes whether the ink-spread attribute was ever set. */
async function countViewTransitions(page: Page): Promise<void> {
  await page.addInitScript(() => {
    window.__vtCalls = 0;
    window.__transitionAttrSeen = false;
    const original = Document.prototype.startViewTransition;
    if (typeof original === 'function') {
      Document.prototype.startViewTransition = function startViewTransition(
        this: Document,
        ...args: Parameters<typeof original>
      ) {
        window.__vtCalls = (window.__vtCalls ?? 0) + 1;
        return original.apply(this, args);
      } as typeof original;
    }
    new MutationObserver(() => {
      if (document.documentElement?.hasAttribute('data-theme-transition')) window.__transitionAttrSeen = true;
    }).observe(document, { subtree: true, attributes: true, attributeFilter: ['data-theme-transition'] });
  });
}

async function storeTheme(page: Page, value: 'system' | 'light' | 'ink'): Promise<void> {
  // Only when nothing is stored, so a reload keeps what the page itself saved.
  await page.addInitScript((theme) => {
    if (window.localStorage.getItem('fcaj:theme') === null) window.localStorage.setItem('fcaj:theme', theme);
  }, value);
}

/** Waits until no ink spread or instant swap is in progress. */
async function waitForThemeIdle(page: Page): Promise<void> {
  await page.waitForFunction(
    () => !document.documentElement.hasAttribute('data-theme-transition') && !document.documentElement.hasAttribute('data-theme-switching'),
  );
}

async function elementShot(page: Page, selector: string): Promise<Buffer> {
  return page.locator(selector).screenshot({ caret: 'initial' });
}

function pixelHex(png: PNG, x: number, y: number): string {
  return `#${rgbAt(png, x, y).map((v) => v.toString(16).padStart(2, '0')).join('')}`;
}

const CERT_PARTICIPATION_ID = '55555555-5555-4555-8555-555555555555';
const CERT_CODE = 'FCAJ-INK1-2P4Q-8R3T-5VWX';

test.describe('Ink theme', () => {
  test.use({ viewport: { width: 1440, height: 900 }, colorScheme: 'light', reducedMotion: 'no-preference' });

  test('ink spread: mid-transition frames Light->Ink and Ink->Light', async ({ page }, testInfo) => {
    await attachCspAndErrorGuards(page);
    await page.addInitScript(() => window.localStorage.setItem('fcaj:theme', 'light'));
    await page.goto('/events', { waitUntil: 'networkidle' });
    const html = page.locator('html');
    await expect(html).toHaveAttribute('data-ink-theme', 'enabled');
    await expect(html).toHaveAttribute('data-theme', 'light');
    const toggle = page.getByRole('button', { name: 'Ink theme' });
    await expect(toggle).toBeVisible();
    await page.evaluate(() => document.fonts.ready.then(() => undefined));

    const report: Record<string, unknown> = {};
    for (const [from, to] of [['light', 'ink'], ['ink', 'light']] as Array<[Theme, Theme]>) {
      const box = await toggle.boundingBox();
      expect(box, 'quick toggle box').not.toBeNull();
      const origin = { x: box!.x + box!.width / 2, y: box!.y + box!.height / 2 };
      // Chromium drops :hover while a view transition runs, so both reference shots are taken with
      // the pointer parked on blank page space and no hover state anywhere.
      await page.mouse.move(PARKED_POINTER.x, PARKED_POINTER.y);
      await page.waitForTimeout(400);
      const beforeBuffer = await screenshot(page);
      await saveFrame(testInfo, `${from}-to-${to}-before.png`, beforeBuffer);
      await page.mouse.click(origin.x, origin.y);

      await page.waitForFunction(
        () => document.getAnimations().filter((a) => String((a.effect as KeyframeEffect | null)?.pseudoElement).includes('view-transition-new')).length >= 2,
      );
      const duration = await page.evaluate(() => {
        const animations = document
          .getAnimations()
          .filter((a) => String((a.effect as KeyframeEffect | null)?.pseudoElement).includes('view-transition-new'));
        for (const animation of animations) animation.pause();
        window.__inkAnimations = animations;
        return Number(animations[0].effect?.getTiming().duration);
      });
      expect(duration).toBeGreaterThanOrEqual(400);
      expect(duration).toBeLessThanOrEqual(650);

      const frames: Array<{ progress: number; buffer: Buffer }> = [];
      for (const progress of [0.35, 0.65]) {
        await page.evaluate(
          (time) =>
            new Promise<void>((resolve) => {
              for (const animation of window.__inkAnimations ?? []) animation.currentTime = time;
              requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
            }),
          progress * duration,
        );
        const buffer = await screenshot(page);
        frames.push({ progress, buffer });
        await saveFrame(testInfo, `${from}-to-${to}-${Math.round(progress * 100)}.png`, buffer);
      }

      await page.evaluate(async () => {
        const animations = window.__inkAnimations ?? [];
        for (const animation of animations) animation.play();
        await Promise.all(animations.map((animation) => animation.finished));
      });
      await expect(html).toHaveAttribute('data-theme', to);
      await expect(html).not.toHaveAttribute('data-theme-transition', /.*/);
      await page.mouse.move(PARKED_POINTER.x, PARKED_POINTER.y);
      await page.waitForTimeout(400);
      const afterBuffer = await screenshot(page);
      await saveFrame(testInfo, `${from}-to-${to}-after.png`, afterBuffer);

      const before = PNG.sync.read(beforeBuffer);
      const after = PNG.sync.read(afterBuffer);
      const target = hexToRgb(THEME_COLOR[to]);
      // Blank header next to the toggle: the new canvas color while the ink spreads.
      const headerPoint = { x: box!.x - 24, y: origin.y };
      const results = frames.map(({ progress, buffer }) => {
        const frame = PNG.sync.read(buffer);
        const rays = analyseFrame(frame, before, after, origin);
        const fronts = rays.filter((ray) => ray.front !== null);
        return {
          progress,
          frame,
          rays,
          fronts,
          originDelta: discDelta(frame, origin, after),
          headerDelta: discDelta(frame, headerPoint, target),
          stats: fronts.length > 0 ? meanAndCv(fronts.map((ray) => ray.front as number)) : { mean: 0, cv: 0 },
        };
      });
      report[`${from}-to-${to}`] = {
        origin,
        duration,
        frames: results.map(({ progress, rays, originDelta, headerDelta, stats }) => ({
          progress,
          originDelta,
          headerDelta,
          meanFront: Math.round(stats.mean),
          cv: Number(stats.cv.toFixed(4)),
          rays: rays.map((ray) => ({
            deg: Number(((ray.angle * 180) / Math.PI).toFixed(2)),
            front: ray.front,
            ramp: ray.ramp,
          })),
        })),
      };

      for (const result of results) {
        const label = `${from}->${to} at ${result.progress * 100}%`;
        // (a) The new theme is fully shown around the click point.
        expect(result.originDelta, `${label}: origin disc matches the new theme`).toBeLessThanOrEqual(COLOR_TOLERANCE);
        expect(result.headerDelta, `${label}: header next to the origin is ${THEME_COLOR[to]}`).toBeLessThanOrEqual(COLOR_TOLERANCE);
        expect(result.fronts.length, `${label}: rays that show the ink front`).toBeGreaterThanOrEqual(3);
        // (b) A feathered edge: at least 8px of intermediate coverage on every ray with a front.
        for (const ray of result.fronts) {
          expect(ray.ramp ?? 0, `${label}: ramp on the ${((ray.angle * 180) / Math.PI).toFixed(1)}deg ray`).toBeGreaterThanOrEqual(8);
        }
        // (c) An uneven front, not a circle.
        expect(result.stats.cv, `${label}: front radius spread`).toBeGreaterThanOrEqual(0.03);
      }
      // (d) The ink keeps spreading: on the rays that show the front in both frames, it moved outward.
      const [early, late] = results;
      const shared = early.rays
        .map((ray, index) => [ray, late.rays[index]] as const)
        .filter(([a, b]) => a.front !== null && b.front !== null);
      expect(shared.length, `${from}->${to}: rays with a front in both frames`).toBeGreaterThanOrEqual(2);
      for (const [a, b] of shared) expect(b.front as number).toBeGreaterThan(a.front as number);
      const mean = (values: number[]) => values.reduce((sum, value) => sum + value, 0) / values.length;
      expect(mean(shared.map(([, b]) => b.front as number))).toBeGreaterThan(mean(shared.map(([a]) => a.front as number)));
      // (e) After the spread, the whole viewport is the target canvas at the corners. The points sit
      // 8px inside each corner: the footer draws a 3px hairline frame on the viewport edges.
      const w = after.width - 9;
      const h = after.height - 9;
      for (const [x, y] of [[8, 8], [w, 8], [8, h], [w, h]]) {
        expect(maxChannelDelta(rgbAt(after, x, y), target), `${from}->${to}: corner ${x},${y}`).toBeLessThanOrEqual(COLOR_TOLERANCE);
      }
      await expect(toggle).toHaveAttribute('aria-pressed', to === 'ink' ? 'true' : 'false');
    }

    mkdirSync(EVIDENCE_DIR, { recursive: true });
    writeFileSync(path.join(EVIDENCE_DIR, 'ink-spread-report.json'), JSON.stringify(report, null, 2));
    await testInfo.attach('ink-spread-report.json', { body: JSON.stringify(report, null, 2), contentType: 'application/json' });
    await assertCleanPage(page, 'ink spread');
  });

  test('contrast: Ink pages meet WCAG 2.2 AA', async ({ page, request }, testInfo) => {
    test.setTimeout(150_000);
    // Stored Ink on a Light OS; reduced motion so focus rings are read at their final value.
    await page.emulateMedia({ colorScheme: 'light', reducedMotion: 'reduce' });
    await attachCspAndErrorGuards(page);
    await page.addInitScript(() => window.localStorage.setItem('fcaj:theme', 'ink'));
    const member = await apiRegisterAndVerify(request, { email: uniqueEmail('ink-contrast'), name: 'Ink Contrast' });

    const roles: Array<{ label: string; credentials?: [string, string]; paths: string[] }> = [
      { label: 'guest', paths: ['/events', '/login'] },
      { label: 'user', credentials: [member.email, member.password], paths: ['/me', '/me/profile/appearance'] },
      { label: 'admin', credentials: [E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD], paths: ['/admin/events'] },
    ];
    const audits: Record<string, { checked: number; skippedUnknownBackground: number; focusRings: Array<{ element: string; ringContrast: number }> }> = {};
    for (const role of roles) {
      await page.context().clearCookies();
      if (role.credentials) await loginViaUi(page, ...role.credentials);
      for (const target of role.paths) {
        await page.goto(target);
        const label = `${role.label} ${target}`;
        const { contrast, focus } = await auditInkPage(page, label, testInfo);
        audits[label] = {
          checked: contrast.checked,
          skippedUnknownBackground: contrast.skippedUnknownBackground,
          focusRings: focus.map(({ element, ringContrast }) => ({ element, ringContrast })),
        };
      }
    }
    mkdirSync(EVIDENCE_DIR, { recursive: true });
    writeFileSync(path.join(EVIDENCE_DIR, 'contrast-report.json'), JSON.stringify(audits, null, 2));
    await assertCleanPage(page, 'contrast audit');
  });

  test('csp: production policy, zero violations', async ({ page }, testInfo) => {
    await attachCspAndErrorGuards(page);
    await storeTheme(page, 'light');
    const response = await page.goto('/events', { waitUntil: 'networkidle' });
    const served = response?.headers()['content-security-policy'] ?? '';
    writeReport('csp-header.txt', `GET ${BASE_URL}/events\nContent-Security-Policy: ${served}\n`);
    await testInfo.attach('csp-header.txt', { body: served, contentType: 'text/plain' });
    // The development CSP the e2e backend serves must be the production policy, directive by directive.
    expect(parseCsp(served)).toEqual(productionCsp());

    const html = page.locator('html');
    const toggle = page.getByRole('button', { name: 'Ink theme' });
    // On the light OS the second click returns to System instead of pinning Light.
    for (const [expected, stored] of [['ink', 'ink'], ['light', 'system'], ['ink', 'ink']]) {
      await toggle.click();
      await expect(html).toHaveAttribute('data-theme', expected);
      await waitForThemeIdle(page);
      expect(await page.evaluate(() => window.localStorage.getItem('fcaj:theme'))).toBe(stored);
    }
    await assertCleanPage(page, 'csp toggles');
  });

  test('no flash of the wrong theme at the first frame', async ({ browser }) => {
    const cases: Array<{ label: string; stored: 'ink' | 'light' | 'system'; os: 'light' | 'dark'; theme: string; scheme: string; bg: string }> = [
      { label: 'stored ink, light OS', stored: 'ink', os: 'light', theme: 'ink', scheme: 'dark', bg: BODY_BG.ink },
      { label: 'stored light, dark OS', stored: 'light', os: 'dark', theme: 'light', scheme: 'light', bg: BODY_BG.light },
      { label: 'stored system, dark OS', stored: 'system', os: 'dark', theme: 'ink', scheme: 'dark', bg: BODY_BG.ink },
    ];
    const report: Record<string, FirstFrame[]> = {};
    for (const scenario of cases) {
      const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, colorScheme: scenario.os });
      const page = await context.newPage();
      await attachCspAndErrorGuards(page);
      await storeTheme(page, scenario.stored);
      await probeFirstFrame(page);
      const frames: FirstFrame[] = [];
      await page.goto('/events');
      frames.push(await readFirstFrame(page));
      await page.reload();
      frames.push(await readFirstFrame(page));
      report[scenario.label] = frames;
      for (const [index, frame] of frames.entries()) {
        const label = `${scenario.label}${index ? ' after reload' : ''}`;
        expect(frame, label).toEqual({ theme: scenario.theme, inkTheme: 'enabled', scheme: scenario.scheme, bg: scenario.bg });
      }
      await assertCleanPage(page, scenario.label);
      await context.close();
    }
    writeReport('first-frame-probe.json', JSON.stringify(report, null, 2));
  });

  test('system follows the OS live without an ink spread', async ({ page }) => {
    await attachCspAndErrorGuards(page);
    await countViewTransitions(page);
    await storeTheme(page, 'system');
    await page.goto('/events', { waitUntil: 'networkidle' });
    const html = page.locator('html');
    await expect(html).toHaveAttribute('data-theme', 'light');
    await page.emulateMedia({ colorScheme: 'dark' });
    await expect(html).toHaveAttribute('data-theme', 'ink');
    await expect(page.locator('meta[name="theme-color"]')).toHaveAttribute('content', THEME_COLOR.ink);
    await page.emulateMedia({ colorScheme: 'light' });
    await expect(html).toHaveAttribute('data-theme', 'light');
    await expect(page.locator('meta[name="theme-color"]')).toHaveAttribute('content', THEME_COLOR.light);
    expect(await page.evaluate(() => window.__vtCalls)).toBe(0);
    expect(await page.evaluate(() => window.localStorage.getItem('fcaj:theme'))).toBe('system');
    await assertCleanPage(page, 'system live');
  });

  test('persistence and cross-tab sync', async ({ context, page, request }) => {
    const member = await apiRegisterAndVerify(request, { email: uniqueEmail('ink-sync'), name: 'Ink Sync' });
    await attachCspAndErrorGuards(page);
    await loginViaUi(page, member.email, member.password);
    const other = await context.newPage();
    await attachCspAndErrorGuards(other);
    await countViewTransitions(other);
    await other.goto('/events', { waitUntil: 'networkidle' });
    await expect(other.locator('html')).toHaveAttribute('data-theme', 'light');

    await page.goto('/me/profile/appearance');
    const group = page.getByRole('radiogroup', { name: 'Theme' });
    await group.getByRole('radio', { name: 'Ink' }).click();
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'ink');
    await expect(group.getByRole('radio', { name: 'Ink' })).toHaveAttribute('aria-checked', 'true');
    expect(await page.evaluate(() => window.localStorage.getItem('fcaj:theme'))).toBe('ink');

    // The other tab follows through the storage event, instantly.
    await expect(other.locator('html')).toHaveAttribute('data-theme', 'ink');
    expect(await other.evaluate(() => window.__vtCalls)).toBe(0);
    await other.reload();
    await expect(other.locator('html')).toHaveAttribute('data-theme', 'ink');
    await assertCleanPage(page, 'sync writer');
    await assertCleanPage(other, 'sync reader');
  });

  test('reduced motion is instant', async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await attachCspAndErrorGuards(page);
    await countViewTransitions(page);
    await storeTheme(page, 'light');
    await page.goto('/events', { waitUntil: 'networkidle' });
    await page.getByRole('button', { name: 'Ink theme' }).click();
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'ink');
    await waitForThemeIdle(page);
    expect(await page.evaluate(() => ({ calls: window.__vtCalls, seen: window.__transitionAttrSeen }))).toEqual({ calls: 0, seen: false });
    await assertCleanPage(page, 'reduced motion');
  });

  test('no View Transition support falls back to an instant switch', async ({ page }) => {
    await attachCspAndErrorGuards(page);
    await page.addInitScript(() => {
      delete (Document.prototype as Partial<Document>).startViewTransition;
    });
    await storeTheme(page, 'light');
    await page.goto('/events', { waitUntil: 'networkidle' });
    expect(await page.evaluate(() => 'startViewTransition' in document)).toBe(false);
    const toggle = page.getByRole('button', { name: 'Ink theme' });
    await toggle.click();
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'ink');
    await toggle.click();
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
    await waitForThemeIdle(page);
    await assertCleanPage(page, 'no view transitions');
  });

  test('rapid toggles settle on the last choice', async ({ page }) => {
    await attachCspAndErrorGuards(page);
    await storeTheme(page, 'light');
    await page.goto('/events', { waitUntil: 'networkidle' });
    const box = await page.getByRole('button', { name: 'Ink theme' }).boundingBox();
    expect(box).not.toBeNull();
    await page.evaluate(() => {
      const times: number[] = [];
      (window as Window & { __clickTimes?: number[] }).__clickTimes = times;
      document.addEventListener('click', () => times.push(performance.now()), true);
    });
    const x = box!.x + box!.width / 2;
    const y = box!.y + box!.height / 2;
    // Real input events through the browser's input pipeline, sent back to back: awaiting
    // page.mouse.click five times adds a protocol round trip per click (60-150 ms on a loaded
    // machine), which alone can exceed the 300 ms budget while the page handles each click in ~1 ms.
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
    const clicks: Promise<unknown>[] = [];
    for (let i = 0; i < 5; i += 1) {
      clicks.push(cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'left', buttons: 1, clickCount: 1 }));
      clicks.push(cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y, button: 'left', buttons: 0, clickCount: 1 }));
    }
    await Promise.all(clicks);
    await cdp.detach();
    const times = await page.evaluate(() => (window as Window & { __clickTimes?: number[] }).__clickTimes ?? []);
    expect(times).toHaveLength(5);
    expect(times[4] - times[0], 'five clicks within 300ms').toBeLessThan(300);
    await page.waitForTimeout(1000);
    const html = page.locator('html');
    await expect(html).toHaveAttribute('data-theme', 'ink');
    await expect(html).not.toHaveAttribute('data-theme-transition', /.*/);
    await expect(html).not.toHaveAttribute('data-theme-switching', /.*/);
    expect(await page.evaluate(() => window.localStorage.getItem('fcaj:theme'))).toBe('ink');
    await expect(page.getByRole('button', { name: 'Ink theme' })).toHaveAttribute('aria-pressed', 'true');
    await assertCleanPage(page, 'rapid toggles');
  });

  test('QR stays scannable in Ink: ticket, certificate, share card and print', async ({ page, request }) => {
    test.setTimeout(150_000);
    const log: string[] = [];
    const record = (label: string, value: string | null) => log.push(`${new Date().toISOString()} ${label}: ${value ?? '<no QR decoded>'}`);

    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const eventId = await apiCreateAndPublishEvent(request, adminAuth, { title: `E2E Ink QR ${Date.now()}`, capacity: 5 });
    const member = await apiRegisterAndVerify(request, { email: uniqueEmail('ink-qr'), name: 'Ink QR Member' });
    const memberAuth = await apiLogin(request, member.email, member.password);
    const participationId = await apiApplyAndApproveMember(request, adminAuth, memberAuth, eventId);
    const ticketRes = await request.get(`${BASE_URL}/api/v1/me/participations/${participationId}/ticket`, { headers: memberAuth.headers });
    expect(ticketRes.ok(), `GET ticket: ${ticketRes.status()}`).toBeTruthy();
    const ticket = (await ticketRes.json()) as { qr_payload: string; ticket_id: string };

    await page.emulateMedia({ reducedMotion: 'reduce' });
    await attachCspAndErrorGuards(page);
    await storeTheme(page, 'ink');
    await loginViaUi(page, member.email, member.password);

    // 1. The on-screen ticket QR.
    await page.goto(`/me/participations/${participationId}/ticket`);
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'ink');
    const ticketQr = page.getByRole('img', { name: /Ticket QR code/i });
    await expect(ticketQr).toBeVisible();
    const onScreen = decodeQrPng(await ticketQr.screenshot({ caret: 'initial' }));
    record('on-screen ticket QR (expected qr_payload)', ticket.qr_payload);
    record('on-screen ticket QR (decoded)', onScreen);
    expect(onScreen).toBe(ticket.qr_payload);

    // 2. The downloaded ticket PNG: a white paper image whatever the theme.
    const [ticketDownload] = await Promise.all([
      page.waitForEvent('download'),
      page.getByRole('button', { name: 'Download ticket' }).filter({ visible: true }).click(),
    ]);
    const ticketPng = readFileSync((await ticketDownload.path())!);
    const ticketImage = PNG.sync.read(ticketPng);
    const ticketDecoded = decodeQrPng(ticketPng);
    record(`downloaded ticket PNG ${ticketDownload.suggestedFilename()} ${ticketImage.width}x${ticketImage.height} pixel(0,0)=${pixelHex(ticketImage, 0, 0)}`, ticketDecoded);
    expect(ticketDecoded).toBe(ticket.qr_payload);
    expect(pixelHex(ticketImage, 0, 0)).toBe('#ffffff');

    // 3. The certificate page, with a mocked certificate (as e2e/share-cards.spec.ts does).
    await page.route(`**/api/v1/me/participations/${CERT_PARTICIPATION_ID}/certificate`, (route) =>
      route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          id: 'cert-ink-e2e-1',
          participation_id: CERT_PARTICIPATION_ID,
          certificate_code: CERT_CODE,
          role_kind: 'attendee',
          recipient_name: member.name,
          event_id: eventId,
          event_title: 'Ink QR certificate check',
          event_starts_at: '2026-10-15T01:30:00Z',
          event_ends_at: '2026-10-15T05:00:00Z',
          event_timezone: 'Asia/Ho_Chi_Minh',
          topic_title: null,
          issued_at: '2026-10-15T06:00:00Z',
        }),
      }),
    );
    const verifyUrl = `${new URL(BASE_URL).origin}/certificates/${CERT_CODE}`;
    await page.goto(`/me/participations/${CERT_PARTICIPATION_ID}/certificate`);
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'ink');
    const certQr = page.getByRole('img', { name: /Certificate verification QR code/i });
    await expect(certQr).toBeVisible();
    const certDecoded = decodeQrPng(await certQr.screenshot({ caret: 'initial' }));
    record('certificate QR on screen (expected verify URL)', verifyUrl);
    record('certificate QR on screen (decoded)', certDecoded);
    expect(certDecoded).toBe(verifyUrl);

    // 4. The certificate share-card PNG.
    await page.getByRole('button', { name: /create share card/i }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog.getByRole('img', { name: /share card preview/i })).toHaveAttribute('src', /^blob:/);
    const [cardDownload] = await Promise.all([
      page.waitForEvent('download'),
      dialog.getByRole('button', { name: /download png/i }).click(),
    ]);
    const cardPng = readFileSync((await cardDownload.path())!);
    const cardImage = PNG.sync.read(cardPng);
    const cardDecoded = decodeQrPng(cardPng);
    record(`share-card PNG ${cardDownload.suggestedFilename()} ${cardImage.width}x${cardImage.height}`, cardDecoded);
    expect(cardDecoded).toBe(verifyUrl);
    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();

    // 5. Print: the certificate sheet is white and its QR decodes while Ink is the screen theme.
    await page.emulateMedia({ media: 'print', reducedMotion: 'reduce' });
    const sheetBuffer = await elementShot(page, '[data-slot="certificate-sheet"]');
    const sheet = PNG.sync.read(sheetBuffer);
    const sheetBg = await page.locator('[data-slot="certificate-sheet"]').evaluate((el) => getComputedStyle(el).backgroundColor);
    const printDecoded = decodeQrPng(sheetBuffer);
    record(`certificate sheet in print ${sheet.width}x${sheet.height} background=${sheetBg} pixel(12,12)=${pixelHex(sheet, 12, 12)}`, printDecoded);
    mkdirSync(REPORT_DIR, { recursive: true });
    writeFileSync(path.join(REPORT_DIR, 'certificate-print-ink.png'), sheetBuffer);
    expect(sheetBg).toBe(LIGHT_CANVAS);
    expect(pixelHex(sheet, 12, 12)).toBe('#ffffff');
    expect(printDecoded).toBe(verifyUrl);
    await page.emulateMedia({ media: 'screen' });

    writeReport('qr-decode.log', `${log.join('\n')}\n`, true);
    await assertCleanPage(page, 'qr decode');
  });

  test('event QR codes stay scannable in Ink, and the new event surfaces meet AA', async ({ page, request }, testInfo) => {
    test.setTimeout(150_000);
    const log: string[] = [];
    const record = (label: string, value: string | null) => log.push(`${new Date().toISOString()} ${label}: ${value ?? '<no QR decoded>'}`);
    const decode = async (name: string) => {
      const qr = page.getByRole('img', { name });
      await expect(qr).toBeVisible();
      return decodeQrPng(await qr.screenshot({ caret: 'initial' }));
    };

    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const eventId = await apiCreateAndPublishEvent(request, adminAuth, { title: `E2E Ink event QR ${Date.now()}`, capacity: 5 });
    const otherEventId = await apiCreateAndPublishEvent(request, adminAuth, { title: `E2E Ink compare ${Date.now()}`, capacity: 5 });
    const pollUrl = `${new URL(BASE_URL).origin}/events/${eventId}`;
    const feedbackUrl = `${pollUrl}#feedback`;
    const audits: Record<string, { checked: number; skippedUnknownBackground: number }> = {};
    const audit = async (label: string) => {
      const { contrast } = await auditInkPage(page, label, testInfo);
      audits[label] = { checked: contrast.checked, skippedUnknownBackground: contrast.skippedUnknownBackground };
    };

    await page.emulateMedia({ reducedMotion: 'reduce' });
    await attachCspAndErrorGuards(page);
    await storeTheme(page, 'ink');
    await loginViaUi(page, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);

    // 1. The Feedback tab's QR card (a paper frame) and its SVG download.
    await page.goto(`/admin/events/${eventId}?tab=feedback`);
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'ink');
    const cardDecoded = await decode('Event feedback QR code');
    record('admin feedback QR card (expected)', feedbackUrl);
    record('admin feedback QR card (decoded)', cardDecoded);
    expect(cardDecoded).toBe(feedbackUrl);
    const [svgDownload] = await Promise.all([
      page.waitForEvent('download'),
      page.getByRole('button', { name: 'Download SVG' }).click(),
    ]);
    const svg = readFileSync((await svgDownload.path())!, 'utf8');
    const fills = [...new Set([...svg.matchAll(/fill="([^"]+)"/g)].map((match) => match[1].toLowerCase()))].sort();
    record(`downloaded ${svgDownload.suggestedFilename()} fill colors`, fills.join(' '));
    expect(fills).toEqual(['#000000', '#ffffff']);
    await audit('admin feedback tab');

    // 2. The standalone feedback presenter. It is a stage, identical in both themes; the visual
    // suite compares its Light and Ink shots.
    await page.goto(`/admin/events/${eventId}/feedback/present`);
    const presenterDecoded = await decode('Event feedback QR code');
    record('feedback presenter QR (decoded)', presenterDecoded);
    expect(presenterDecoded).toBe(feedbackUrl);

    // 3. The live-poll presenter (a stage) in both QR destinations.
    await page.goto(`/admin/events/${eventId}/live-polls/present`);
    const pollDecoded = await decode('Live poll QR code');
    record('poll presenter, Poll destination (expected)', pollUrl);
    record('poll presenter, Poll destination (decoded)', pollDecoded);
    expect(pollDecoded).toBe(pollUrl);
    await page.getByRole('group', { name: 'QR destination' }).getByRole('button', { name: 'Feedback' }).click();
    const pollFeedbackDecoded = await decode('Event feedback QR code');
    record('poll presenter, Feedback destination (decoded)', pollFeedbackDecoded);
    expect(pollFeedbackDecoded).toBe(feedbackUrl);

    // 4. The scan target, the event page with its spots-remaining bar, and the event comparison.
    await page.goto(`/events/${eventId}#feedback`);
    await expect(page.getByRole('region', { name: 'Event feedback' })).toBeVisible();
    await audit('event feedback notice');
    await page.goto(`/events/${eventId}`);
    await expect(page.locator('[data-slot="spots-remaining"]')).toBeVisible();
    await audit('event detail with spots remaining');
    await page.goto(`/admin/analytics/compare?event_a=${eventId}&event_b=${otherEventId}`);
    await expect(page.getByRole('tablist', { name: 'Attendee groups' })).toBeVisible();
    await audit('compare events');

    writeReport('event-qr-decode.log', `${log.join('\n')}\n`);
    writeReport('event-surfaces-contrast.json', JSON.stringify(audits, null, 2));
    await assertCleanPage(page, 'event qr decode');
  });

  test.describe('with the Ink switch off', () => {
    // The Ink theme is a runtime switch on /admin/settings (ADR-057 Addendum 1): turn it off for
    // this scenario and restore the previous value afterwards.
    let inkWasOn = true;
    test.beforeAll(async ({ request }) => {
      const admin = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
      inkWasOn = await apiFeatureSwitch(admin, INK_SWITCH);
      if (inkWasOn) await apiSetFeatureSwitch(admin, INK_SWITCH, false);
    });
    test.afterAll(async ({ request }) => {
      const admin = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
      if ((await apiFeatureSwitch(admin, INK_SWITCH)) !== inkWasOn) {
        await apiSetFeatureSwitch(admin, INK_SWITCH, inkWasOn);
      }
    });

    test('flag-off keeps the preference and shows Light', async ({ page, request }) => {
      await attachCspAndErrorGuards(page);
      await page.emulateMedia({ colorScheme: 'dark' });
      await storeTheme(page, 'ink');
      await page.goto('/events', { waitUntil: 'networkidle' });
      const html = page.locator('html');
      await expect(html).toHaveAttribute('data-ink-theme', 'disabled');
      await expect(html).toHaveAttribute('data-theme', 'light');
      await expect(page.locator('meta[name="theme-color"]')).toHaveAttribute('content', THEME_COLOR.light);
      await expect(page.getByRole('button', { name: 'Ink theme' })).toHaveCount(0);
      await expect(page.getByRole('radio', { name: 'Ink' })).toHaveCount(0);
      expect(await page.evaluate(() => window.localStorage.getItem('fcaj:theme'))).toBe('ink');
      const script = await request.get('/theme-init.js');
      expect(script.ok()).toBeTruthy();
      expect(await script.text()).toContain("'disabled'");
      await assertCleanPage(page, 'flag off');
    });
  });
});

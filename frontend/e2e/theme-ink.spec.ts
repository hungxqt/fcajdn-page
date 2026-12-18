import { mkdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { expect, test, type Page, type TestInfo } from '@playwright/test';
import { PNG } from 'pngjs';
import { THEME_COLOR } from '../src/lib/theme/palette.generated';
import {
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  apiRegisterAndVerify,
  assertCleanPage,
  attachCspAndErrorGuards,
  loginViaUi,
  uniqueEmail,
} from './helpers';

declare global {
  interface Window {
    __inkAnimations?: Animation[];
  }
}

type Theme = keyof typeof THEME_COLOR;
interface Point {
  x: number;
  y: number;
}

const EVIDENCE_DIR = path.resolve(process.env.THEME_EVIDENCE_DIR ?? '../.agents/tasks/ink-theme/evidence/ink-spread');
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
});

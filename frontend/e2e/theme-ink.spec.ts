import { mkdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { expect, test, type Page, type TestInfo } from '@playwright/test';
import { PNG } from 'pngjs';
import { THEME_COLOR } from '../src/lib/theme/palette.generated';
import { assertCleanPage, attachCspAndErrorGuards } from './helpers';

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
});

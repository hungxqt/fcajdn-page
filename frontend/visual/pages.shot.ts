import fs from 'node:fs';
import path from 'node:path';
import { test, type Page } from '@playwright/test';
import type { VisualState } from './global-setup';
import { GLOBAL_MASKS, REDACTIONS, ROUTES, type Redaction, type Role } from './routes';

/** Fixed instant for Date.now()/new Date() in the page: 2026-11-21 10:00 (UTC+7). */
const FIXED_TIME = new Date('2026-11-21T03:00:00Z');
const OUT = path.resolve(process.env.VISUAL_OUT ?? path.join(import.meta.dirname, 'out'));
const stateFile = path.join(import.meta.dirname, '.cache', 'state.json');

const FREEZE_CSS = `
*, *::before, *::after {
  animation: none !important;
  transition: none !important;
  caret-color: transparent !important;
  scroll-behavior: auto !important;
}`;

function resolvePath(template: string, ids: VisualState['ids']): string | null {
  let missing = false;
  const out = template.replace(/\{(\w+)\}/g, (_, key: keyof VisualState['ids']) => {
    const v = ids[key];
    if (!v) missing = true;
    return v ?? '';
  });
  return missing ? null : out;
}

async function signIn(page: Page, role: Role, state: VisualState) {
  if (role === 'guest') return;
  const t = state.tokens[role];
  // Client clock is frozen at FIXED_TIME, so expiry is relative to it.
  const expires = FIXED_TIME.getTime() + 24 * 3600 * 1000;
  await page.addInitScript(
    ([token, exp]) => {
      window.sessionStorage.setItem('eventhub_access_token', token);
      window.sessionStorage.setItem('eventhub_token_expires_at', exp);
    },
    [t.accessToken, String(expires)],
  );
}

async function settle(page: Page) {
  await page.waitForLoadState('networkidle');
  await page.evaluate(() => document.fonts.ready);
  // LoadingState renders a .spin icon; wait until none is left.
  await page.waitForFunction(() => document.querySelectorAll('.spin, [aria-busy="true"]').length === 0, null, {
    timeout: 15_000,
  });
  await page.waitForLoadState('networkidle');
  await page.waitForTimeout(250);
}

/** Rewrites server-computed ages/timestamps to fixed text so the layout is identical on every run. */
async function redact(page: Page, pathname: string) {
  await page.evaluate(
    ([rules, path]: [Redaction[], string]) => {
      for (const rule of rules) {
        if (rule.leaf) {
          const re = new RegExp(rule.leaf.pattern);
          for (const el of Array.from(document.querySelectorAll('body *'))) {
            if (el.childElementCount === 0 && re.test(el.textContent ?? '')) {
              el.textContent = (el.textContent ?? '').replace(re, rule.leaf.replacement);
            }
          }
        }
        if (rule.row) {
          const re = new RegExp(rule.row.label);
          for (const row of Array.from(document.querySelectorAll(rule.row.selector))) {
            const first = row.firstElementChild;
            const last = row.lastElementChild;
            if (first && last && first !== last && re.test(first.textContent ?? '')) {
              last.textContent = rule.row.replacement;
            }
          }
        }
        if (rule.fixed && rule.fixed.routes.includes(path)) {
          for (const el of Array.from(document.querySelectorAll(rule.fixed.selector))) {
            el.textContent = rule.fixed.replacement;
          }
        }
      }
    },
    [REDACTIONS, pathname] as [Redaction[], string],
  );
}

for (const role of ['guest', 'user', 'admin'] as Role[]) {
  test.describe(role, () => {
    for (const route of ROUTES.filter((r) => r.roles.includes(role))) {
      test(route.slug, async ({ page }, info) => {
        const state = JSON.parse(fs.readFileSync(stateFile, 'utf8')) as VisualState;
        const target = resolvePath(route.path, state.ids);
        test.skip(target === null, `no seed record for ${route.path}`);

        await page.clock.setFixedTime(FIXED_TIME);
        await signIn(page, role, state);
        await page.goto(target as string);
        await page.addStyleTag({ content: FREEZE_CSS });
        await settle(page);

        await redact(page, new URL(page.url()).pathname);
        const masks = [...GLOBAL_MASKS, ...(route.mask ?? [])].map((s) => page.locator(s));
        const file = path.join(OUT, info.project.name, `${role}__${route.slug}.png`);
        await page.screenshot({
          path: file,
          fullPage: true,
          animations: 'disabled',
          caret: 'hide',
          mask: masks,
          maskColor: '#808080',
        });
      });
    }
  });
}

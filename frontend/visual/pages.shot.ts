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
  const session = state.sessions[role];
  const baseUrl = process.env.BASE_URL ?? 'http://localhost:5173';
  await page.context().addCookies([
    {
      name: session.cookieName,
      value: session.cookieValue,
      url: baseUrl,
      httpOnly: true,
      sameSite: 'Lax',
    },
  ]);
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

interface RedactionReport {
  id: string;
  inScope: boolean;
  matched: number;
  changed: number;
}

/**
 * Rewrites server-computed ages/timestamps to fixed text so the layout is identical on every run.
 * Returns one report per rule. Rules outside their routes only count matches (nothing is changed).
 * The shot fails when a rule matches on a route it is not scoped to, or changes more than `max`.
 */
async function redact(page: Page, pathname: string, label: string) {
  const reports = await page.evaluate(
    ([rules, current]: [Redaction[], string]) => {
      const squash = (s: string | null | undefined) => (s ?? '').replace(/\s+/g, ' ').trim();
      return rules.map((rule) => {
        const inScope = new RegExp(rule.routes).test(current);
        const re = new RegExp(rule.pattern);
        const labelRe = rule.label ? new RegExp(rule.label.pattern) : null;
        let matched = 0;
        let changed = 0;
        for (const el of Array.from(document.querySelectorAll(rule.selector))) {
          if (rule.label && labelRe) {
            const lab = rule.label.selector === ':scope' ? el : el.querySelector(rule.label.selector);
            if (!lab || !labelRe.test(squash(lab.textContent))) continue;
          }
          const node = rule.target ? el.querySelector(rule.target) : el;
          if (!node || !re.test(squash(node.textContent))) continue;
          matched += 1;
          if (!inScope) continue;
          const before = node.textContent ?? '';
          const after = squash(before).replace(re, rule.replacement);
          if (after !== before) {
            node.textContent = after;
            changed += 1;
          }
        }
        return { id: rule.id, inScope, matched, changed };
      });
    },
    [REDACTIONS, pathname] as [Redaction[], string],
  );
  const problems: string[] = [];
  for (const r of reports as RedactionReport[]) {
    const rule = REDACTIONS.find((x) => x.id === r.id)!;
    if (r.inScope || r.matched > 0) console.log(`redact ${label} ${pathname} ${r.id} matched=${r.matched} changed=${r.changed}`);
    if (!r.inScope && r.matched > 0) problems.push(`${r.id} matches ${r.matched} node(s) outside its routes`);
    if (r.inScope && r.changed > rule.max) problems.push(`${r.id} changed ${r.changed} nodes, max ${rule.max}`);
  }
  if (problems.length) throw new Error(`redaction scope violated on ${pathname}: ${problems.join('; ')}`);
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
        // Light projects pin Light (not System), Ink projects store Ink, before the init script reads it.
        await page.addInitScript((theme) => window.localStorage.setItem('fcaj:theme', theme), info.project.name.endsWith('-ink') ? 'ink' : 'light');
        await page.goto(target as string);
        await page.addStyleTag({ content: FREEZE_CSS });
        await settle(page);

        await redact(page, new URL(page.url()).pathname, [info.project.name, role, route.slug].join(' '));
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

import { expect, test, type Page } from '@playwright/test';
import {
  apiAdminSession,
  apiEnableCommunityRealtime,
  apiRecordContribution,
  createMember,
  fixtureMonth,
  type FixtureMember,
} from './contributions-helpers';
import {
  assertCleanPage,
  assertNoHorizontalOverflow,
  attachCspAndErrorGuards,
  loginViaUi,
  type ApiSession,
} from './helpers';

/**
 * Community leaderboard (ADR-056, design section 6): the guest and empty boards, podium geometry
 * with long names, the contribution page by click and keyboard with focus on its <h1>, back
 * navigation, the opt-in setting, the SSE notice, and 375 px overflow.
 */

const LONG_NAMES = [
  'Nguyễn Hoàng Phương Thảo Bảo Ngọc Trần Lê Contributor With A Long Name',
  'Phạm Minh Khôi Nguyên Đặng Hữu Thiện Contributor Who Volunteers Often',
  'Võ Thị Thanh Hương Lam Khánh Linh Contributor From Da Nang University',
];
/** 3 podium places plus 26 list rows: two board pages (page size 25). */
const RANKED_MEMBERS = 30;

let admin: ApiSession;
let members: FixtureMember[] = [];
let boardMonth: { year: number; month: number; at: string };
let boardUrl: string;

function monthBoard(m: { year: number; month: number }, extra = ''): string {
  return `/leaderboard?period=month&year=${m.year}&month=${m.month}${extra}`;
}

async function gotoBoard(page: Page, url: string): Promise<void> {
  await page.goto(url);
  await expect(page.getByRole('heading', { level: 1, name: 'Community Leaderboard' })).toBeVisible();
}

test.describe('Community leaderboard', () => {
  test.beforeAll(async ({ request }) => {
    test.setTimeout(240_000);
    admin = await apiAdminSession(request);
    boardMonth = fixtureMonth(0);
    boardUrl = monthBoard(boardMonth);
    members = [];
    for (let i = 0; i < RANKED_MEMBERS; i += 1) {
      const name = LONG_NAMES[i] ?? `Leaderboard Member ${String(i + 1).padStart(2, '0')} ${Date.now().toString(36)}`;
      const member = await createMember(request, name);
      await apiRecordContribution(admin, member.id, {
        points: 900 - i * 10,
        contributedAt: boardMonth.at,
        description: `E2E fixture contribution ${i + 1}`,
      });
      members.push(member);
    }
  });

  test('guest view and the empty board', async ({ page }) => {
    await attachCspAndErrorGuards(page);
    await gotoBoard(page, '/leaderboard?period=month&year=2001&month=1');
    await expect(page.getByText('No ranked members for January 2001')).toBeVisible();
    await expect(page.locator('#main-content').getByRole('link', { name: 'Sign in' })).toBeVisible();
    await expect(page.locator('[data-slot="leaderboard-podium"]')).toHaveCount(0);

    await gotoBoard(page, boardUrl);
    await expect(page.locator('[data-slot="podium-card"]')).toHaveCount(3);
    await expect(page.locator('[data-slot="podium-card"]').first()).toContainText(LONG_NAMES[0]);
    await expect(page.locator('[data-slot="my-ranking"]')).toHaveCount(0);
    await expect(page.locator('[data-slot="rank-range"]')).toContainText('Showing ranks 4');
    await assertCleanPage(page, 'guest leaderboard');
  });

  test('podium geometry at 1024 and 1440 px with long names', async ({ page }) => {
    await attachCspAndErrorGuards(page);
    await page.emulateMedia({ reducedMotion: 'reduce' });
    for (const width of [1024, 1440]) {
      await page.setViewportSize({ width, height: 900 });
      await gotoBoard(page, boardUrl);
      const cards = page.locator('[data-slot="leaderboard-podium"] [data-slot="podium-card"]');
      await expect(cards).toHaveCount(3);
      const boxes = await cards.evaluateAll((els) =>
        els.map((el) => {
          const r = el.getBoundingClientRect();
          return { height: r.height, bottom: r.bottom };
        }),
      );
      const [top1, top2, top3] = boxes;
      for (const other of [top2, top3]) {
        const ratio = top1.height / other.height;
        expect(ratio, `Top 1 height ratio at ${width}px (${top1.height} / ${other.height})`).toBeGreaterThanOrEqual(1.15);
        expect(ratio, `Top 1 height ratio at ${width}px (${top1.height} / ${other.height})`).toBeLessThanOrEqual(1.2);
        expect(Math.abs(top1.bottom - other.bottom), `podium bottoms at ${width}px`).toBeLessThanOrEqual(1);
      }
      await assertNoHorizontalOverflow(page, `podium at ${width}px`);
    }
    await assertCleanPage(page, 'podium geometry');
  });

  test('no horizontal overflow at 375 px', async ({ page }) => {
    await attachCspAndErrorGuards(page);
    await page.setViewportSize({ width: 375, height: 812 });
    await gotoBoard(page, boardUrl);
    await expect(page.locator('[data-slot="podium-card"]')).toHaveCount(3);
    await assertNoHorizontalOverflow(page, 'leaderboard at 375px');
    await page.goto(`/members/${members[0].id}/contributions`);
    await expect(page.locator('[data-page-heading]')).toHaveText(LONG_NAMES[0]);
    await assertNoHorizontalOverflow(page, 'contribution page at 375px');
    await assertCleanPage(page, '375px');
  });

  for (const reducedMotion of ['no-preference', 'reduce'] as const) {
    test(`opens the contribution page by click and keyboard, focusing its h1 (${reducedMotion})`, async ({ page }) => {
      await attachCspAndErrorGuards(page);
      await page.emulateMedia({ reducedMotion });
      await gotoBoard(page, boardUrl);

      await page.locator('[data-slot="podium-card"]').first().click();
      await expect(page).toHaveURL(new RegExp(`/members/${members[0].id}/contributions$`));
      const heading = page.locator('[data-page-heading]');
      await expect(heading).toHaveText(LONG_NAMES[0]);
      await expect(heading).toBeFocused();
      await expect(page.locator('html')).not.toHaveAttribute('data-page-transition', /.*/);

      await page.goBack();
      await expect(page).toHaveURL(new RegExp(`period=month&year=${boardMonth.year}&month=${boardMonth.month}`));
      const row = page.locator('[data-slot="ranking-row"]').first();
      await expect(row).toBeVisible();
      await row.focus();
      await page.keyboard.press('Enter');
      await expect(page).toHaveURL(new RegExp(`/members/${members[3].id}/contributions$`));
      await expect(heading).toHaveText(members[3].name);
      await expect(heading).toBeFocused();
      await assertCleanPage(page, `contribution page navigation (${reducedMotion})`);
    });
  }

  test('back navigation restores the page and period', async ({ page }) => {
    await attachCspAndErrorGuards(page);
    const pageTwo = monthBoard(boardMonth, '&page=2');
    await gotoBoard(page, pageTwo);
    const rows = page.locator('ol.lb-rows[start]');
    await expect(rows).toHaveAttribute('start', '29');
    await page.locator('[data-slot="ranking-row"]').first().click();
    await expect(page).toHaveURL(/\/members\/[^/]+\/contributions$/);

    await page.goBack();
    await expect(page).toHaveURL(new RegExp(`period=month&year=${boardMonth.year}&month=${boardMonth.month}&page=2$`));
    await expect(rows).toHaveAttribute('start', '29');

    await page.goForward();
    await expect(page.locator('[data-page-heading]')).toBeVisible();
    await page.getByRole('link', { name: /Back to leaderboard/ }).click();
    await expect(page).toHaveURL(new RegExp(`period=month&year=${boardMonth.year}&month=${boardMonth.month}&page=2$`));
    await expect(rows).toHaveAttribute('start', '29');
    await assertCleanPage(page, 'back navigation');
  });

  test('a member opts in through settings and sees themself on the board', async ({ page, request }) => {
    await attachCspAndErrorGuards(page);
    const ownMonth = fixtureMonth(1);
    const member = await createMember(request, `Opt In Member ${Date.now().toString(36)}`, { optIn: false });
    await apiRecordContribution(admin, member.id, { points: 42, contributedAt: ownMonth.at });

    await gotoBoard(page, monthBoard(ownMonth));
    await expect(page.getByText(member.name)).toHaveCount(0);

    await loginViaUi(page, member.email, member.password);
    await page.goto('/me/profile#member-profile');
    const section = page.locator('#member-profile');
    const optIn = section.getByRole('switch', { name: /Show me on the community leaderboard/i });
    await expect(optIn).toBeDisabled();
    await section.getByRole('switch', { name: /Make my community profile public/i }).click();
    await expect(optIn).toBeEnabled();
    await optIn.click();
    await section.getByRole('button', { name: /Save community profile/i }).click();
    await expect(section.getByText(/Community profile settings saved and published/i)).toBeVisible();

    await gotoBoard(page, monthBoard(ownMonth));
    await expect(page.locator('[data-slot="podium-card"]').filter({ hasText: member.name })).toBeVisible();
    await expect(page.locator('[data-slot="my-ranking"]')).toBeVisible();
    await assertCleanPage(page, 'opt-in');
  });

  test('shows the update notice after an admin adjustment (SSE)', async ({ page }) => {
    await attachCspAndErrorGuards(page);
    await apiEnableCommunityRealtime(admin);
    // R3-7: one watcher interval (3 s in development) plus 1 s before the first ledger write.
    await new Promise((resolve) => setTimeout(resolve, 4_000));

    const stream = page.waitForResponse(
      (res) => res.url().includes('/api/v1/events/stream') && res.status() === 200,
      { timeout: 10_000 },
    );
    await gotoBoard(page, boardUrl);
    await stream;
    await expect(page.locator('[data-slot="podium-card"]')).toHaveCount(3);
    await expect(page.getByText('The leaderboard has new results.')).toHaveCount(0);

    await apiRecordContribution(admin, members[RANKED_MEMBERS - 1].id, {
      entryType: 'adjustment',
      points: 5,
      contributedAt: boardMonth.at,
      description: 'E2E realtime adjustment',
    });
    await expect(page.getByText('The leaderboard has new results.')).toBeVisible({ timeout: 15_000 });
    await page.getByRole('button', { name: 'Refresh' }).click();
    await expect(page.getByText('The leaderboard has new results.')).toHaveCount(0);
    await assertCleanPage(page, 'leaderboard SSE notice');
  });
});

import { expect, test, type Page } from '@playwright/test';
import { THEME_COLOR } from '../src/lib/theme/palette.generated';
import {
  INK_SWITCH,
  LEADERBOARD_SWITCH,
  apiAdminSession,
  apiFeatureSwitch,
  apiSetFeatureSwitch,
} from './contributions-helpers';
import {
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  assertCleanPage,
  attachCspAndErrorGuards,
  loginViaUi,
  type ApiSession,
} from './helpers';

/**
 * Runtime feature switches on /admin/settings (Addendum 2026-12-20 (1), design 4.15): Ink off on
 * the next load and back on; the leaderboard off through step-up and back on. Each test restores
 * both switches when it finishes.
 */

let admin: ApiSession;
let initial: Record<string, boolean> = {};

async function switchRow(page: Page, label: string) {
  await page.goto('/admin/settings');
  const toggle = page.getByRole('switch', { name: label, exact: true });
  await expect(toggle).toBeVisible();
  return toggle;
}

async function confirmStepUp(page: Page): Promise<void> {
  const dialog = page.getByRole('dialog', { name: 'Verify your identity' });
  await expect(dialog).toBeVisible();
  await dialog.getByLabel('Current password').fill(E2E_ADMIN_PASSWORD);
  await dialog.getByRole('button', { name: 'Confirm password' }).click();
  await expect(dialog).toHaveCount(0);
}

test.describe('Admin feature switches', () => {
  test.beforeAll(async ({ request }) => {
    admin = await apiAdminSession(request);
    initial = {
      [INK_SWITCH]: await apiFeatureSwitch(admin, INK_SWITCH),
      [LEADERBOARD_SWITCH]: await apiFeatureSwitch(admin, LEADERBOARD_SWITCH),
    };
    // Both scenarios start from "on".
    if (!initial[INK_SWITCH]) await apiSetFeatureSwitch(admin, INK_SWITCH, true);
    if (!initial[LEADERBOARD_SWITCH]) await apiSetFeatureSwitch(admin, LEADERBOARD_SWITCH, true);
  });

  test.afterEach(async () => {
    for (const key of [INK_SWITCH, LEADERBOARD_SWITCH]) {
      if (!(await apiFeatureSwitch(admin, key))) await apiSetFeatureSwitch(admin, key, true);
    }
  });

  test.afterAll(async () => {
    for (const key of [INK_SWITCH, LEADERBOARD_SWITCH]) {
      if ((await apiFeatureSwitch(admin, key)) !== initial[key]) {
        await apiSetFeatureSwitch(admin, key, initial[key]);
      }
    }
  });

  test('Ink off shows Light on the next load and keeps the preference; on restores it', async ({ browser, page }) => {
    await attachCspAndErrorGuards(page);
    await loginViaUi(page, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const toggle = await switchRow(page, 'Ink theme');
    await expect(toggle).toBeChecked();
    await toggle.click();
    await expect(page.getByText('Ink theme is now off.')).toBeVisible();
    await expect(toggle).not.toBeChecked();

    const visitorContext = await browser.newContext({ colorScheme: 'dark' });
    try {
      const visitor = await visitorContext.newPage();
      await attachCspAndErrorGuards(visitor);
      await visitor.addInitScript(() => {
        if (window.localStorage.getItem('fcaj:theme') === null) window.localStorage.setItem('fcaj:theme', 'ink');
      });
      await visitor.goto('/events', { waitUntil: 'networkidle' });
      const html = visitor.locator('html');
      await expect(html).toHaveAttribute('data-ink-theme', 'disabled');
      await expect(html).toHaveAttribute('data-theme', 'light');
      await expect(visitor.locator('meta[name="theme-color"]')).toHaveAttribute('content', THEME_COLOR.light);
      await expect(visitor.getByRole('button', { name: 'Ink theme' })).toHaveCount(0);
      await expect(visitor.getByRole('radio', { name: 'Ink' })).toHaveCount(0);
      expect(await visitor.evaluate(() => window.localStorage.getItem('fcaj:theme'))).toBe('ink');
      await assertCleanPage(visitor, 'ink switched off');

      await toggle.click();
      await expect(page.getByText('Ink theme is now on.')).toBeVisible();
      await expect(toggle).toBeChecked();

      await visitor.reload({ waitUntil: 'networkidle' });
      await expect(html).toHaveAttribute('data-ink-theme', 'enabled');
      await expect(html).toHaveAttribute('data-theme', 'ink');
      expect(await visitor.evaluate(() => window.localStorage.getItem('fcaj:theme'))).toBe('ink');
      await assertCleanPage(visitor, 'ink switched back on');
    } finally {
      await visitorContext.close();
    }
    await assertCleanPage(page, 'admin settings (ink)');
  });

  test('the leaderboard switch needs step-up; off shows not found, on restores the page', async ({ browser, page }) => {
    await attachCspAndErrorGuards(page);
    await loginViaUi(page, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const toggle = await switchRow(page, 'Community leaderboard');
    await expect(toggle).toBeEnabled();
    await expect(toggle).toBeChecked();
    await toggle.click();
    await confirmStepUp(page);
    await expect(page.getByText('Community leaderboard is now off.')).toBeVisible();
    await expect(toggle).not.toBeChecked();

    const guestContext = await browser.newContext();
    try {
      const guest = await guestContext.newPage();
      await attachCspAndErrorGuards(guest);
      await guest.goto('/leaderboard');
      await expect(guest.getByRole('heading', { level: 1, name: 'Page not found' })).toBeVisible();

      await toggle.click();
      await confirmStepUp(page);
      await expect(page.getByText('Community leaderboard is now on.')).toBeVisible();
      await expect(toggle).toBeChecked();

      // A new page load: the community-features config is cached for the session.
      const fresh = await guestContext.newPage();
      await attachCspAndErrorGuards(fresh);
      await fresh.goto('/leaderboard');
      await expect(fresh.getByRole('heading', { level: 1, name: 'Community Leaderboard' })).toBeVisible();
      await assertCleanPage(fresh, 'leaderboard back on');
    } finally {
      await guestContext.close();
    }
    await assertCleanPage(page, 'admin settings (leaderboard)');
  });
});

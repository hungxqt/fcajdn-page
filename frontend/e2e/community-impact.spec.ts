import { expect, test } from '@playwright/test';
import {
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  assertCleanPage,
  assertNoHorizontalOverflow,
  attachCspAndErrorGuards,
  loginViaUi,
} from './helpers';

test.describe('Community Impact Dashboard & Admin Analytics', () => {
  test('public visitor views /impact, switches window & granularity without CSP violations, and admin inspects /admin/analytics', async ({
    browser,
  }) => {
    const publicCtx = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const publicPage = await publicCtx.newPage();
    await attachCspAndErrorGuards(publicPage);

    const impactRespPromise = publicPage.waitForResponse(
      (res) => res.url().includes('/api/v1/community/impact') && res.request().method() === 'GET',
    );
    await publicPage.goto('/impact');
    const impactResp = await impactRespPromise;
    expect(impactResp.status()).toBe(200);
    expect(impactResp.headers()['cache-control'] ?? '').toContain('max-age=300');

    await expect(publicPage.getByRole('heading', { name: 'Community Impact Dashboard' })).toBeVisible();
    await expect(publicPage.getByRole('heading', { name: 'Community contribution pillars' })).toBeVisible();
    await assertNoHorizontalOverflow(publicPage, '/impact (desktop)');
    await assertCleanPage(publicPage, '/impact (desktop)');

    await publicPage.getByRole('button', { name: 'Quarterly' }).click();
    await expect(publicPage.getByRole('heading', { name: /quarterly/i })).toBeVisible();

    await publicPage.getByRole('button', { name: 'All time' }).click();
    await assertCleanPage(publicPage, '/impact (all time + quarterly)');

    await publicPage.setViewportSize({ width: 375, height: 812 });
    await assertNoHorizontalOverflow(publicPage, '/impact (375x812)');
    await assertCleanPage(publicPage, '/impact (375x812)');
    await publicCtx.close();

    const adminCtx = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const adminPage = await adminCtx.newPage();
    await attachCspAndErrorGuards(adminPage);
    await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);

    await adminPage.goto('/admin/analytics');
    await expect(adminPage.getByRole('heading', { name: 'Longitudinal analytics' })).toBeVisible();
    await expect(adminPage.getByRole('heading', { name: 'Speakers & CFP pipeline' })).toBeVisible();
    await expect(adminPage.getByRole('heading', { name: 'Topic bank & live engagement' })).toBeVisible();

    await adminPage.getByLabel('Lookback window').selectOption('all');
    await adminPage.getByLabel('Granularity').selectOption('quarterly');
    await expect(adminPage.getByText('Rollup: quarterly')).toBeVisible();
    await assertNoHorizontalOverflow(adminPage, '/admin/analytics (desktop)');
    await assertCleanPage(adminPage, '/admin/analytics');
    await adminCtx.close();
  });
});

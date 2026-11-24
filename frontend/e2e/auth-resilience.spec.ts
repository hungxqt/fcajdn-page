import { expect, test } from '@playwright/test';
import {
  apiRegisterAndVerify,
  assertCleanPage,
  attachCspAndErrorGuards,
  uniqueEmail,
} from './helpers';

test.describe('Resilient auth bootstrap, duplicate submit prevention & transient failure handling', () => {
  test('guest login completes in 2 requests (/bootstrap + /login) and stores zero Web Storage tokens', async ({
    browser,
    request,
  }) => {
    const member = await apiRegisterAndVerify(request, {
      email: uniqueEmail('e2e-resilient-login'),
      name: 'Resilient Auth Member',
      subscribe: false,
    });

    const ctx = await browser.newContext();
    const page = await ctx.newPage();
    await attachCspAndErrorGuards(page);

    const authRequests: Array<{ method: string; path: string }> = [];
    page.on('request', (req) => {
      const url = new URL(req.url());
      if (url.pathname.startsWith('/api/v1/auth/') || url.pathname === '/api/v1/me') {
        authRequests.push({ method: req.method(), path: url.pathname });
      }
    });

    await page.goto('/login');
    await expect(page.locator('#login-email')).toBeVisible();

    expect(
      authRequests.filter((r) => r.path === '/api/v1/auth/bootstrap'),
      'Expected exactly one GET /api/v1/auth/bootstrap during page load',
    ).toHaveLength(1);
    expect(
      authRequests.some((r) => r.path === '/api/v1/me' || r.path === '/api/v1/auth/csrf'),
      'Expected no redundant /me or /csrf calls when /bootstrap succeeds',
    ).toBe(false);

    await page.locator('#login-email').fill(member.email);
    await page.locator('#login-password').fill(member.password);
    await page.locator('form button[type="submit"]').click();
    await page.waitForURL((url) => !url.pathname.startsWith('/login'));

    expect(
      authRequests.filter((r) => r.path === '/api/v1/auth/login'),
      'Expected exactly one POST /api/v1/auth/login',
    ).toHaveLength(1);

    const storageCounts = await page.evaluate(() => ({
      local: window.localStorage.length,
      session: window.sessionStorage.length,
    }));
    expect(storageCounts.local).toBe(0);
    expect(storageCounts.session).toBe(0);

    await assertCleanPage(page, '/events');
    await ctx.close();
  });

  test('prevents duplicate POST /api/v1/auth/login on rapid double-click under slow network', async ({
    browser,
    request,
  }) => {
    const member = await apiRegisterAndVerify(request, {
      email: uniqueEmail('e2e-double-click'),
      name: 'Double Click Member',
      subscribe: false,
    });

    const ctx = await browser.newContext();
    const page = await ctx.newPage();
    await attachCspAndErrorGuards(page);

    let loginPostCount = 0;
    await page.route('**/api/v1/auth/login', async (route) => {
      loginPostCount += 1;
      await new Promise((r) => setTimeout(r, 350));
      await route.continue();
    });

    await page.goto('/login');
    await page.locator('#login-email').fill(member.email);
    await page.locator('#login-password').fill(member.password);

    const submitBtn = page.locator('form button[type="submit"]');
    await submitBtn.dblclick();
    await page.waitForURL((url) => !url.pathname.startsWith('/login'));

    expect(loginPostCount).toBe(1);
    await assertCleanPage(page, '/events');
    await ctx.close();
  });

  test('recovers bootstrap transient 503 and enforces 429 cooldown without losing typed credentials', async ({
    browser,
    request,
  }) => {
    const member = await apiRegisterAndVerify(request, {
      email: uniqueEmail('e2e-429-cooldown'),
      name: 'Cooldown Member',
      subscribe: false,
    });

    const ctx = await browser.newContext();
    const page = await ctx.newPage();
    await attachCspAndErrorGuards(page);

    let bootstrapAttempts = 0;
    await page.route('**/api/v1/auth/bootstrap', async (route) => {
      bootstrapAttempts += 1;
      if (bootstrapAttempts === 1) {
        await route.fulfill({
          status: 503,
          contentType: 'application/json',
          body: JSON.stringify({ error: 'service_unavailable', description: 'Upstream warming' }),
        });
        return;
      }
      await route.continue();
    });

    let return429Once = true;
    await page.route('**/api/v1/auth/login', async (route) => {
      if (return429Once) {
        return429Once = false;
        await route.fulfill({
          status: 429,
          contentType: 'application/json',
          headers: { 'Retry-After': '2' },
          body: JSON.stringify({
            error: 'rate_limited',
            description: 'Rate limit exceeded',
            errors: { retry_after_seconds: 2 },
          }),
        });
        return;
      }
      await route.continue();
    });

    await page.goto('/login');
    await expect(page.locator('#login-email')).toBeVisible();
    expect(bootstrapAttempts).toBe(2);

    await page.locator('#login-email').fill(member.email);
    await page.locator('#login-password').fill(member.password);
    await page.locator('form button[type="submit"]').click();

    const submitBtn = page.locator('form button[type="submit"]');
    await expect(submitBtn).toBeDisabled();
    await expect(submitBtn).toContainText(/Wait \ds/);
    await expect(page.locator('#login-email')).toHaveValue(member.email);
    await expect(page.locator('#login-password')).toHaveValue(member.password);

    await expect(submitBtn).toBeEnabled({ timeout: 5_000 });
    await submitBtn.click();
    await page.waitForURL((url) => !url.pathname.startsWith('/login'));
    await assertCleanPage(page, '/events');
    await ctx.close();
  });
});

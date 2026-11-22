import { expect, test } from '@playwright/test';
import {
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  apiApplyAndApproveMember,
  apiCreateAndPublishEvent,
  apiLogin,
  apiRegisterAndVerify,
  assertCleanPage,
  assertNoHorizontalOverflow,
  attachCspAndErrorGuards,
  loginViaUi,
  uniqueEmail,
} from './helpers';

test.describe('Mobile 375x812 viewport zero horizontal overflow', () => {
  test('public, auth, member ticket, mobile drawer dialog, and admin routes fit 375x812 without overflow', async ({
    browser,
    request,
  }) => {
    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const eventTitle = `E2E Mobile Event ${Date.now()}`;
    const eventId = await apiCreateAndPublishEvent(request, adminAuth.accessToken, {
      title: eventTitle,
      capacity: 5,
    });

    const member = await apiRegisterAndVerify(request, {
      email: uniqueEmail('e2e-mobile-member'),
      name: 'E2E Mobile Member',
      subscribe: false,
    });
    const memberAuth = await apiLogin(request, member.email, member.password);
    const participationId = await apiApplyAndApproveMember(
      request,
      adminAuth.accessToken,
      memberAuth.accessToken,
      eventId,
    );

    const mobileViewport = { width: 375, height: 812 };

    // 1. Public & Auth routes + mobile <dialog> drawer
    const publicCtx = await browser.newContext({ viewport: mobileViewport });
    const publicPage = await publicCtx.newPage();
    await attachCspAndErrorGuards(publicPage);

    for (const route of ['/events', '/events?view=calendar', `/events/${eventId}`, '/login', '/register']) {
      await publicPage.goto(route);
      await expect(publicPage.locator('main')).toBeVisible();
      if (route === '/events?view=calendar') {
        await expect(
          publicPage.getByRole('region', { name: /Lịch sự kiện|Event calendar/i }),
        ).toBeVisible();
      }
      await assertNoHorizontalOverflow(publicPage, route);
      await assertCleanPage(publicPage, route);
    }

    // Open mobile <dialog> drawer and verify zero overflow & toggles inside drawer
    await publicPage.goto('/events');
    await publicPage.locator('button.mobile-menu-trigger').click();
    const drawer = publicPage.locator('dialog.drawer-dialog[open]');
    await expect(drawer).toBeVisible();
    await assertNoHorizontalOverflow(publicPage, 'mobile-drawer-open');
    await drawer.getByRole('button', { name: 'English' }).click();
    await expect(publicPage.locator('html')).toHaveAttribute('lang', 'en');
    await drawer.getByRole('button', { name: /Close|Đóng/i }).click();
    await expect(drawer).toBeHidden();
    await assertCleanPage(publicPage, 'mobile-drawer-close');
    await publicCtx.close();

    // 2. Member /me and QR ticket at 375x812
    const memberCtx = await browser.newContext({ viewport: mobileViewport });
    const memberPage = await memberCtx.newPage();
    await attachCspAndErrorGuards(memberPage);
    await loginViaUi(memberPage, member.email, member.password);

    for (const route of ['/me', `/me/participations/${participationId}/ticket`]) {
      await memberPage.goto(route);
      await expect(memberPage.locator('main')).toBeVisible();
      if (route.endsWith('/ticket')) {
        await expect(memberPage.locator('svg.ticket-qr-svg')).toBeVisible();
      }
      await assertNoHorizontalOverflow(memberPage, route);
      await assertCleanPage(memberPage, route);
    }
    await memberCtx.close();

    // 3. Admin /admin/users and /admin/check-in at 375x812
    const adminCtx = await browser.newContext({ viewport: mobileViewport });
    const adminPage = await adminCtx.newPage();
    await attachCspAndErrorGuards(adminPage);
    await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);

    for (const route of ['/admin/users', `/admin/check-in?event_id=${encodeURIComponent(eventId)}`]) {
      await adminPage.goto(route);
      await expect(adminPage.locator('main')).toBeVisible();
      await assertNoHorizontalOverflow(adminPage, route);
      await assertCleanPage(adminPage, route);
    }
    await adminCtx.close();
  });
});

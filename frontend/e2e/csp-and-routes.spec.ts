import { expect, test } from '@playwright/test';
import {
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

test.describe('Strict CSP headers and zero violations across all routes', () => {
  test('public, member, ticket QR, theme/i18n toggles, and admin routes emit zero CSP violations', async ({
    browser,
    request,
  }) => {
    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const eventTitle = `E2E CSP Route Event ${Date.now()}`;
    const eventId = await apiCreateAndPublishEvent(request, adminAuth.accessToken, {
      title: eventTitle,
      capacity: 5,
    });

    const member = await apiRegisterAndVerify(request, {
      email: uniqueEmail('e2e-csp-member'),
      name: 'E2E CSP Member',
      subscribe: false,
    });
    const memberAuth = await apiLogin(request, member.email, member.password);
    const participationId = await apiApplyAndApproveMember(
      request,
      adminAuth.accessToken,
      memberAuth.accessToken,
      eventId,
    );

    // 1. Public & Auth routes (unauthenticated context)
    const publicCtx = await browser.newContext();
    const publicPage = await publicCtx.newPage();
    await attachCspAndErrorGuards(publicPage);

    const eventsResponse = await publicPage.goto('/events');
    expect(eventsResponse).not.toBeNull();
    const cspHeader = eventsResponse!.headers()['content-security-policy'] ?? '';
    expect(cspHeader).toContain("style-src 'self'");
    expect(cspHeader).toContain("script-src 'self'");
    await expect(publicPage.locator('h1')).toBeVisible();
    await assertCleanPage(publicPage, '/events');

    // Stage 3 theme + VI/EN i18n toggles with zero CSP violations
    await publicPage.locator('html').waitFor({ state: 'attached' });
    await expect(publicPage.locator('html')).toHaveAttribute('lang', 'vi');
    await publicPage.getByRole('button', { name: 'English' }).click();
    await expect(publicPage.locator('html')).toHaveAttribute('lang', 'en');
    await publicPage.getByRole('button', { name: /Dark|Tối/ }).click();
    await expect(publicPage.locator('html')).toHaveAttribute('data-theme', 'dark');
    await publicPage.getByRole('button', { name: 'Tiếng Việt' }).click();
    await expect(publicPage.locator('html')).toHaveAttribute('lang', 'vi');
    await assertCleanPage(publicPage, 'theme-and-locale-toggle');

    // Lazy @fullcalendar/react chunk load & grid render
    await publicPage.goto('/events?view=calendar');
    const calendarRegion = publicPage.getByRole('region', {
      name: /Lịch sự kiện|Event calendar/i,
    });
    await expect(calendarRegion).toBeVisible();
    await expect(calendarRegion.getByRole('table').first()).toBeVisible();
    await assertCleanPage(publicPage, '/events?view=calendar');

    // Event detail overview + program tab
    await publicPage.goto(`/events/${eventId}`);
    await expect(publicPage.getByRole('heading', { name: eventTitle })).toBeVisible();
    await assertCleanPage(publicPage, `/events/${eventId} overview`);
    await publicPage.getByRole('tab', { name: /Chương trình & Diễn giả/i }).click();
    await assertCleanPage(publicPage, `/events/${eventId} program`);

    for (const route of ['/login', '/register', '/forgot-password', '/unsubscribe']) {
      await publicPage.goto(route);
      await expect(publicPage.locator('main')).toBeVisible();
      await assertCleanPage(publicPage, route);
    }
    await publicCtx.close();

    // 2. Authenticated member routes & QR ticket
    const memberCtx = await browser.newContext();
    const memberPage = await memberCtx.newPage();
    await attachCspAndErrorGuards(memberPage);
    await loginViaUi(memberPage, member.email, member.password);

    for (const route of ['/me', '/settings/notifications', '/me/participations']) {
      await memberPage.goto(route);
      await expect(memberPage.locator('main')).toBeVisible();
      await assertCleanPage(memberPage, route);
    }

    await memberPage.goto(`/me/participations/${participationId}/ticket`);
    await expect(memberPage.locator('svg.ticket-qr-svg')).toBeVisible();
    await expect(memberPage.locator('code.ticket-id-code')).toBeVisible();
    await assertCleanPage(memberPage, `/me/participations/${participationId}/ticket`);
    await memberCtx.close();

    // 3. Authenticated Admin routes (including check-in QR scanner UI)
    const adminCtx = await browser.newContext();
    const adminPage = await adminCtx.newPage();
    await attachCspAndErrorGuards(adminPage);
    await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);

    const adminRoutes = [
      '/admin/events',
      '/admin/registrations',
      '/admin/waitlist',
      '/admin/review',
      '/admin/users',
      `/admin/check-in?event_id=${encodeURIComponent(eventId)}`,
      '/admin/notifications',
      '/admin/settings',
    ];

    for (const route of adminRoutes) {
      await adminPage.goto(route);
      await expect(adminPage.locator('main')).toBeVisible();
      if (route.startsWith('/admin/check-in')) {
        await expect(adminPage.locator('#manual-ticket-id')).toBeVisible();
      }
      await assertCleanPage(adminPage, route);
    }
    await adminCtx.close();
  });
});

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
  test('public, member, ticket QR, calendar, and admin routes emit zero CSP violations', async ({
    browser,
    request,
  }) => {
    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const eventTitle = `E2E CSP Route Event ${Date.now()}`;
    const eventId = await apiCreateAndPublishEvent(request, adminAuth, {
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
      adminAuth,
      memberAuth,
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

    await publicPage.goto('/topic-bank');
    await expect(publicPage.getByRole('heading', { name: 'Community topic bank' })).toBeVisible();
    await assertCleanPage(publicPage, '/topic-bank');

    await publicPage.goto('/impact');
    await expect(publicPage.getByRole('heading', { name: 'Community Impact Dashboard' })).toBeVisible();
    await assertCleanPage(publicPage, '/impact');

    // English document lang attribute check with zero CSP violations
    await publicPage.locator('html').waitFor({ state: 'attached' });
    await expect(publicPage.locator('html')).toHaveAttribute('lang', 'en');

    // Lazy @fullcalendar/react chunk load & grid render
    await publicPage.goto('/events?view=calendar');
    const calendarRegion = publicPage.getByRole('region', {
      name: /Event calendar/i,
    });
    await expect(calendarRegion).toBeVisible();
    await expect(calendarRegion.getByRole('table').first()).toBeVisible();
    await assertCleanPage(publicPage, '/events?view=calendar');

    // Event detail overview, agenda & speakers sections
    await publicPage.goto(`/events/${eventId}`);
    await expect(publicPage.getByRole('heading', { name: eventTitle })).toBeVisible();
    await expect(publicPage.getByRole('heading', { name: 'About this event' })).toBeVisible();
    await expect(publicPage.getByRole('heading', { name: 'Agenda' })).toBeVisible();
    await expect(publicPage.getByRole('heading', { name: 'Speakers' })).toBeVisible();
    await assertCleanPage(publicPage, `/events/${eventId}`);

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
    await expect(memberPage.getByRole('img', { name: /Ticket QR code/i })).toBeVisible();
    await expect(memberPage.locator('code[aria-label^="Ticket code "]')).toBeVisible();
    await assertCleanPage(memberPage, `/me/participations/${participationId}/ticket`);
    await memberCtx.close();

    // 3. Authenticated Admin routes (including check-in QR scanner UI)
    const adminCtx = await browser.newContext();
    const adminPage = await adminCtx.newPage();
    await attachCspAndErrorGuards(adminPage);
    await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);

    const adminRoutes = [
      '/admin/events',
      '/admin/topic-bank',
      '/admin/registrations',
      '/admin/participation-tracking',
      '/admin/review',
      '/admin/users',
      `/admin/check-in?event_id=${encodeURIComponent(eventId)}`,
      '/admin/notifications',
      '/admin/chatops',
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

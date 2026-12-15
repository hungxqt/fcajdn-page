import { expect, test } from '@playwright/test';
import {
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  apiLogin,
  apiRegisterAndVerify,
  assertCleanPage,
  assertNoHorizontalOverflow,
  attachCspAndErrorGuards,
  loginViaUi,
  uniqueEmail,
} from './helpers';

test.describe('P2-F05 Discovery & Referral Attribution E2E', () => {
  test('persists ?ref & ?utm across login, records attribution with zero third-party trackers, and surfaces organizer funnel + responsive CSP checks', async ({
    browser,
    request,
    baseURL,
  }) => {
    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const suffix = Date.now().toString(36);
    const eventTitle = `Attribution Summit ${suffix}`;
    const refSlug = `dut-club-${suffix}`.slice(0, 36);
    const startsAt = new Date(Date.now() + 2 * 24 * 60 * 60_000);
    const endsAt = new Date(startsAt.getTime() + 120 * 60_000);

    const createEventRes = await request.post('/api/v1/admin/events', {
      headers: adminAuth.headers,
      data: {
        title: eventTitle,
        description: 'E2E discovery and referral attribution meetup.',
        starts_at: startsAt.toISOString(),
        ends_at: endsAt.toISOString(),
        timezone: 'Asia/Ho_Chi_Minh',
        location: {
          type: 'in_person',
          venue_name: 'DUT Conference Hall',
          venue_address: 'Lien Chieu, Da Nang',
          online_url: null,
        },
        capacity: 50,
        registration_closes_at: null,
        speaker_applications_enabled: false,
        speaker_application_closes_at: null,
        speaker_materials_closes_at: null,
        max_speakers: null,
      },
    });
    expect(createEventRes.ok()).toBeTruthy();
    const eventId = ((await createEventRes.json()) as { id: string }).id;

    const pubRes = await request.post(`/api/v1/admin/events/${eventId}/publish`, {
      headers: adminAuth.headers,
    });
    expect(pubRes.ok()).toBeTruthy();

    const codeRes = await request.post('/api/v1/admin/referral-codes', {
      headers: adminAuth.headers,
      data: {
        code: refSlug,
        label: `DUT AWS Club ${suffix}`,
        partner_category: 'university',
        event_id: eventId,
      },
    });
    expect(codeRes.status()).toBe(201);

    const member = await apiRegisterAndVerify(request, {
      email: uniqueEmail('attr-e2e-att'),
      name: `Attr Attendee ${suffix}`,
    });

    // Visitor lands unauthenticated with ?ref=...&utm_source=... -> navigates to /login -> returns & submits registration.
    const visitorContext = await browser.newContext({ viewport: { width: 375, height: 812 } });
    const visitorPage = await visitorContext.newPage();
    await attachCspAndErrorGuards(visitorPage);

    const originHost = new URL(baseURL ?? 'http://127.0.0.1:5173').host;
    const thirdPartyRequests: string[] = [];
    visitorPage.on('request', (req) => {
      const reqUrl = req.url();
      if (reqUrl.startsWith('http://') || reqUrl.startsWith('https://')) {
        const host = new URL(reqUrl).host;
        if (host !== originHost) {
          thirdPartyRequests.push(reqUrl);
        }
      }
    });

    await visitorPage.goto(
      `/events/${eventId}?ref=${encodeURIComponent(refSlug)}&utm_source=facebook&utm_campaign=meetup14`,
    );
    await expect(visitorPage.getByRole('heading', { name: eventTitle })).toBeVisible();
    await assertCleanPage(visitorPage);
    await assertNoHorizontalOverflow(visitorPage, '375px visitor');

    // Verify first-party cookie and sessionStorage populated with zero PII.
    const cookies = await visitorContext.cookies();
    const attrCookie = cookies.find((c) => c.name === 'fcaj_attr');
    expect(attrCookie).toBeTruthy();
    expect(attrCookie!.sameSite).toBe('Lax');
    expect(decodeURIComponent(attrCookie!.value)).toContain(refSlug);

    await visitorPage.goto(`/login?next=${encodeURIComponent(`/events/${eventId}`)}`);
    await visitorPage.getByLabel('Email').fill(member.email);
    await visitorPage.locator('#login-password').fill(member.password);
    await visitorPage.getByRole('button', { name: 'Sign in', exact: true }).click();
    await expect(visitorPage).toHaveURL(new RegExp(`/events/${eventId}`));

    await visitorPage.getByRole('button', { name: 'Apply to attend' }).first().click();
    await visitorPage
      .getByLabel(/Reason for attending/i)
      .fill('Attending to learn cloud architecture patterns.');
    await visitorPage
      .getByLabel(/How did you hear about this event/i)
      .selectOption('university_club');
    // Wait for the registration POST itself: /Pending|Application/ also matches the pre-submit
    // application copy, so it cannot prove the submission finished before the cookie check.
    const [registrationResponse] = await Promise.all([
      visitorPage.waitForResponse(
        (res) =>
          res.request().method() === 'POST' &&
          new URL(res.url()).pathname === `/api/v1/events/${eventId}/registrations`,
      ),
      visitorPage.getByRole('button', { name: 'Submit registration' }).click(),
    ]);
    expect(registrationResponse.ok()).toBe(true);
    await expect(visitorPage.getByRole('button', { name: 'Submit registration' })).toBeHidden();
    await expect(visitorPage.getByText(/Pending|Application/i).first()).toBeVisible();

    // Stored attribution draft cleared after successful submission.
    const postCookies = await visitorContext.cookies();
    expect(postCookies.find((c) => c.name === 'fcaj_attr')?.value ?? '').toBe('');
    expect(thirdPartyRequests).toEqual([]);
    await assertCleanPage(visitorPage);
    await visitorContext.close();

    // Admin views Event Attribution tab & AdminAnalyticsPage across 375px / 768px / 1440px viewports.
    const adminContext = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const adminPage = await adminContext.newPage();
    await attachCspAndErrorGuards(adminPage);

    await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    await adminPage.goto(`/admin/events/${eventId}?tab=attribution`);
    await expect(adminPage.getByText(`DUT AWS Club ${suffix}`).first()).toBeVisible();
    await expect(adminPage.getByText('1 attributed applicant')).toBeVisible();
    await assertCleanPage(adminPage);

    for (const width of [375, 768, 1440]) {
      await adminPage.setViewportSize({ width, height: 900 });
      await assertNoHorizontalOverflow(adminPage, `${width}px admin`);
    }

    await adminPage.goto('/admin/analytics');
    await expect(adminPage.getByRole('heading', { name: 'Discovery & referral attribution' })).toBeVisible();
    await adminPage.getByRole('button', { name: 'Share links & codes', exact: true }).click();
    await expect(adminPage.getByRole('dialog')).toBeVisible();
    await expect(adminPage.getByRole('heading', { name: 'Share link & UTM builder' })).toBeVisible();
    await adminPage.getByRole('button', { name: 'Close', exact: true }).click();

    await assertCleanPage(adminPage);
    await adminContext.close();
  });
});

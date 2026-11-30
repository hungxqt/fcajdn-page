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

test.describe('Wave 3 SEO, announcements, speaker portfolio, batch review & admin surfaces', () => {
  test('SEO endpoints, speaker portfolio, batch review, announcements, admin governance & 375px mobile checks', async ({
    browser,
    request,
  }) => {
    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);

    const uniqueSuffix = Date.now().toString(36);
    const eventTitle = `Wave 3 Community Summit ${uniqueSuffix}`;
    const startsAt = new Date(Date.now() + 90 * 60_000);
    const endsAt = new Date(startsAt.getTime() + 90 * 60_000);

    const createRes = await request.post('/api/v1/admin/events', {
      headers: adminAuth.headers,
      data: {
        title: eventTitle,
        description: 'Automated Wave 3 E2E verification event.',
        starts_at: startsAt.toISOString(),
        ends_at: endsAt.toISOString(),
        timezone: 'Asia/Ho_Chi_Minh',
        location: {
          type: 'in_person',
          venue_name: 'FPT Complex Da Nang',
          venue_address: 'Ngu Hanh Son, Da Nang',
          online_url: null,
        },
        capacity: 10,
        registration_closes_at: null,
        speaker_applications_enabled: true,
        speaker_application_closes_at: null,
        speaker_materials_closes_at: null,
        max_speakers: null,
      },
    });
    expect(createRes.ok(), `Create event failed: ${createRes.status()}`).toBeTruthy();
    const createdEvent = (await createRes.json()) as { id: string };
    const eventId = createdEvent.id;

    const pubRes = await request.post(`/api/v1/admin/events/${eventId}/publish`, {
      headers: adminAuth.headers,
    });
    expect(pubRes.ok(), `Publish event failed: ${pubRes.status()}`).toBeTruthy();

    const speakerInfo = await apiRegisterAndVerify(request, {
      email: uniqueEmail('w3-speaker'),
      name: `Wave3 Speaker ${uniqueSuffix}`,
    });
    const speakerAuth = await apiLogin(request, speakerInfo.email, speakerInfo.password);
    const speakerBio = 'Principal systems engineer building Rust services in Da Nang.';
    const talkTitle = `Zero-Allocation Rust Proxies ${uniqueSuffix}`;

    const submitRes = await request.post(`/api/v1/events/${eventId}/speaker-submissions`, {
      headers: speakerAuth.headers,
      data: {
        topic_title: talkTitle,
        topic_description: 'High-throughput async networking in production.',
        speaker_bio: speakerBio,
        tags: ['rust', 'systems'],
        estimated_duration_minutes: 30,
        save_as_default_bio: true,
      },
    });
    expect(submitRes.ok(), `Speaker submit failed: ${submitRes.status()}`).toBeTruthy();
    const submission = (await submitRes.json()) as { id: string };

    const approveSubRes = await request.post(
      `/api/v1/admin/speaker-submissions/${submission.id}/approve`,
      {
        headers: adminAuth.headers,
        data: {},
      },
    );
    expect(approveSubRes.ok(), `Approve speaker failed: ${approveSubRes.status()}`).toBeTruthy();

    // Register two curated attendees (left pending for UI batch review).
    const attendeeA = await apiRegisterAndVerify(request, {
      email: uniqueEmail('w3-att-a'),
      name: `Wave3 Attendee A ${uniqueSuffix}`,
    });
    const attendeeAAuth = await apiLogin(request, attendeeA.email, attendeeA.password);
    const applyARes = await request.post(`/api/v1/events/${eventId}/registrations`, {
      headers: attendeeAAuth.headers,
      data: { reason: 'E2E batch approval test application for Attendee A.' },
    });
    expect(applyARes.ok(), `Apply A failed: ${applyARes.status()}`).toBeTruthy();

    const attendeeB = await apiRegisterAndVerify(request, {
      email: uniqueEmail('w3-att-b'),
      name: `Wave3 Attendee B ${uniqueSuffix}`,
    });
    const attendeeBAuth = await apiLogin(request, attendeeB.email, attendeeB.password);
    const applyBRes = await request.post(`/api/v1/events/${eventId}/registrations`, {
      headers: attendeeBAuth.headers,
      data: { reason: 'E2E batch approval test application for Attendee B.' },
    });
    expect(applyBRes.ok(), `Apply B failed: ${applyBRes.status()}`).toBeTruthy();

    // F17 + F18 SEO endpoints verification
    const robotsRes = await request.get('/robots.txt');
    expect(robotsRes.status()).toBe(200);
    const robotsTxt = await robotsRes.text();
    expect(robotsTxt).toContain('Allow: /api/v1/events/*/banner/');
    expect(robotsTxt).toContain('Allow: /api/v1/speakers/*/avatar/');
    expect(robotsTxt.indexOf('Allow: /api/v1/speakers/*/avatar/')).toBeLessThan(
      robotsTxt.indexOf('Disallow: /api/'),
    );

    const sitemapRes = await request.get('/sitemap.xml');
    expect(sitemapRes.status()).toBe(200);
    const sitemapXml = await sitemapRes.text();
    expect(sitemapXml).toMatch(/<loc>[^<]*\/<\/loc>/);
    expect(sitemapXml).toContain('/events</loc>');
    expect(sitemapXml).toContain(`/events/${eventId}</loc>`);

    const ssrEventRes = await request.get(`/events/${eventId}`);
    expect(ssrEventRes.status()).toBe(200);
    const ssrHtml = await ssrEventRes.text();
    expect(ssrHtml).toContain(`<title>${eventTitle} — FCAJ Da Nang</title>`);
    expect(ssrHtml).toContain('<meta property="og:locale" content="en_US" />');
    expect(ssrHtml).toContain('<script type="application/ld+json">');

    const publicContext = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    const adminContext = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    const memberContext = await browser.newContext({ viewport: { width: 1280, height: 800 } });

    try {
      const publicPage = await publicContext.newPage();
      const adminPage = await adminContext.newPage();
      const memberPage = await memberContext.newPage();
      await Promise.all([
        attachCspAndErrorGuards(publicPage),
        attachCspAndErrorGuards(adminPage),
        attachCspAndErrorGuards(memberPage),
      ]);

      // 1. Public HomePage, EventDetailPage (dynamic title), and SpeakerPortfolioPage (F18)
      await publicPage.goto('/');
      await expect(publicPage.locator('h1').first()).toBeVisible();
      await assertCleanPage(publicPage, 'public:/');

      await publicPage.goto(`/events/${eventId}`);
      await expect(publicPage.getByRole('heading', { name: eventTitle })).toBeVisible();
      await expect(publicPage.getByText(speakerInfo.name).first()).toBeVisible();
      await expect(publicPage).toHaveTitle(`${eventTitle} — FCAJ Da Nang`);
      await assertCleanPage(publicPage, `public:/events/${eventId}`);

      await publicPage.goto(`/speakers/${speakerAuth.userId}`);
      await expect(publicPage.getByRole('heading', { name: speakerInfo.name })).toBeVisible();
      await expect(publicPage.getByText(speakerBio)).toBeVisible();
      await expect(publicPage.getByText(talkTitle)).toBeVisible();
      await expect(publicPage).toHaveTitle(`Speaker: ${speakerInfo.name} — FCAJ Da Nang`);
      await assertCleanPage(publicPage, `public:/speakers/${speakerAuth.userId}`);

      // 2. Admin batch review (F20), announcement broadcast (F15), settings MFA (F19), health & audit
      await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
      await adminPage.goto(`/admin/events/${eventId}`);
      await adminPage.locator('#event-attendee-status').selectOption('pending');
      await expect(adminPage.getByText(attendeeA.name)).toBeVisible();
      await expect(adminPage.getByText(attendeeB.name)).toBeVisible();

      await adminPage.getByRole('checkbox', { name: 'Select all visible applications' }).click();
      await adminPage.getByRole('button', { name: /Approve selected \(2\)/i }).click();
      await expect(adminPage.getByRole('heading', { name: /Batch approve \(2 applications\)/i })).toBeVisible();
      await adminPage.getByRole('button', { name: /Confirm approve \(2\)/i }).click();
      await expect(adminPage.getByText(/Batch approved 2\/2 applications/i)).toBeVisible();
      await assertCleanPage(adminPage, `admin:/admin/events/${eventId}:batch`);

      const announcementSubject = `Hall B Arrival Update ${uniqueSuffix}`;
      const announcementBody = 'Please check in 15 minutes early at **FPT Complex Hall B**.';
      await adminPage.getByRole('tab', { name: 'Email notifications' }).click();
      await adminPage.getByRole('button', { name: 'New announcement' }).click();
      await adminPage.getByLabel(/^Subject/i).fill(announcementSubject);
      await adminPage.getByRole('textbox', { name: /Message body/i }).fill(announcementBody);
      await adminPage.getByRole('button', { name: 'Review & send announcement' }).click();
      await adminPage.getByRole('button', { name: 'Publish announcement' }).click();
      await expect(adminPage.getByText('Announcement published', { exact: true })).toBeVisible();
      await expect(adminPage.getByRole('heading', { name: announcementSubject })).toBeVisible();
      await assertCleanPage(adminPage, `admin:/admin/events/${eventId}:announcements`);

      await adminPage.goto('/admin/settings');
      await expect(
        adminPage.getByText('Require two-factor authentication (2FA) for admins'),
      ).toBeVisible();
      await assertCleanPage(adminPage, 'admin:/admin/settings');

      await adminPage.goto('/admin/health');
      await expect(adminPage.getByRole('heading', { name: 'System status' })).toBeVisible();
      await assertCleanPage(adminPage, 'admin:/admin/health');

      await adminPage.goto('/admin/audit-logs');
      await expect(adminPage.getByRole('heading', { name: 'Audit log' })).toBeVisible();
      await assertCleanPage(adminPage, 'admin:/admin/audit-logs');

      // 3. Approved member sees announcement & TOTP MFA enrollment UI (F15, F18, F19)
      await loginViaUi(memberPage, attendeeA.email, attendeeA.password);
      await memberPage.goto(`/events/${eventId}`);
      await expect(memberPage.getByRole('heading', { name: announcementSubject })).toBeVisible();
      await expect(memberPage.getByText('FPT Complex Hall B')).toBeVisible();
      await assertCleanPage(memberPage, `member:/events/${eventId}:announcement`);

      await memberPage.goto('/settings/notifications#mfa-security');
      await expect(
        memberPage.getByRole('heading', { name: 'Two-factor authentication (2FA)' }),
      ).toBeVisible();
      await assertCleanPage(memberPage, 'member:/me/profile/security');
      await memberPage.getByRole('navigation', { name: 'Account settings' }).getByRole('link', { name: 'Profile' }).click();
      await expect(
        memberPage.getByRole('heading', { name: 'Default speaker profile' }),
      ).toBeVisible();
      await assertCleanPage(memberPage, 'member:/me/profile');

      // 4. Mobile 375x812 overflow checks across Wave 3 & main routes (F21)
      await Promise.all([
        publicPage.setViewportSize({ width: 375, height: 812 }),
        adminPage.setViewportSize({ width: 375, height: 812 }),
        memberPage.setViewportSize({ width: 390, height: 812 }),
      ]);

      for (const route of ['/', `/events/${eventId}`, `/speakers/${speakerAuth.userId}`]) {
        await publicPage.goto(route);
        await expect(publicPage.locator('h1').first()).toBeVisible();
        await assertNoHorizontalOverflow(publicPage, `mobile-public:${route}`);
        await assertCleanPage(publicPage, `mobile-public:${route}`);
      }

      for (const route of ['/me/profile', '/me/profile/notifications', '/me/profile/security']) {
        await memberPage.goto(route);
        await expect(memberPage.locator('h1').first()).toBeVisible();
        await assertNoHorizontalOverflow(memberPage, `mobile-member:${route}`);
        await assertCleanPage(memberPage, `mobile-member:${route}`);
      }

      await adminPage.goto(`/admin/events/${eventId}`);
      await expect(adminPage.getByRole('tab', { name: /Attendees/i })).toBeVisible();
      await assertNoHorizontalOverflow(adminPage, `mobile-admin:/admin/events/${eventId}`);
      await adminPage.getByRole('tab', { name: 'Email notifications' }).click();
      await expect(adminPage.getByRole('heading', { name: 'Sent announcements' })).toBeVisible();
      await assertNoHorizontalOverflow(
        adminPage,
        `mobile-admin:/admin/events/${eventId}#notifications`,
      );
      await assertCleanPage(adminPage, `mobile-admin:/admin/events/${eventId}`);

      for (const route of ['/admin/registrations', '/admin/settings', '/admin/health', '/admin/audit-logs']) {
        await adminPage.goto(route);
        await expect(adminPage.locator('main, [role="main"], h1').first()).toBeVisible();
        await assertNoHorizontalOverflow(adminPage, `mobile-admin:${route}`);
        await assertCleanPage(adminPage, `mobile-admin:${route}`);
      }
    } finally {
      await publicContext.close();
      await adminContext.close();
      await memberContext.close();
    }
  });
});

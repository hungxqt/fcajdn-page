import { expect, test } from '@playwright/test';
import {
  BASE_URL,
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  apiCreateAndPublishEvent,
  apiLogin,
  apiRegisterAndVerify,
  attachCspAndErrorGuards,
  assertCleanPage,
  loginViaUi,
  uniqueEmail,
} from './helpers';

async function gotoAndWaitForSse(page: import('@playwright/test').Page, url: string): Promise<void> {
  const sseStreamPromise = page.waitForResponse(
    (res) => res.url().includes('/api/v1/events/stream') && res.status() === 200,
    { timeout: 10_000 },
  );
  await page.goto(url);
  await sseStreamPromise;
}

test.describe('System-wide Realtime SSE & Centralized Feature Flags E2E', () => {
  test('propagates cross-role mutations without reload and enforces centralized feature flags', async ({
    browser,
    request,
  }) => {
    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);

    // Ensure baseline feature flags are enabled before running.
    const baselineFlagRes = await request.patch(`${BASE_URL}/api/v1/admin/settings/realtime`, {
      headers: adminAuth.headers,
      data: {
        enabled: true,
        modules: {
          'realtime.public_events': true,
          'realtime.event_details': true,
          'realtime.attendee_registration': true,
          'realtime.checkin': true,
          'realtime.speaker_proposals': true,
          'realtime.review_queue': true,
          'realtime.live_qa': true,
          'realtime.announcements': true,
          'realtime.event_resources': true,
          'realtime.admin_dashboard': true,
        },
      },
    });
    expect(baselineFlagRes.ok()).toBeTruthy();

    const attendeeCreds = await apiRegisterAndVerify(request, {
      email: uniqueEmail('sse-att'),
      name: 'Lan Realtime Attendee',
    });
    const attendeeAuth = await apiLogin(request, attendeeCreds.email, attendeeCreds.password);

    const speakerCreds = await apiRegisterAndVerify(request, {
      email: uniqueEmail('sse-spk'),
      name: 'Minh Realtime Speaker',
    });
    const speakerAuth = await apiLogin(request, speakerCreds.email, speakerCreds.password);

    const speakerTwoCreds = await apiRegisterAndVerify(request, {
      email: uniqueEmail('sse-spk2'),
      name: 'Hoa Realtime Speaker',
    });
    const speakerTwoAuth = await apiLogin(request, speakerTwoCreds.email, speakerTwoCreds.password);

    // Start in 15 minutes so check-in window and live event features are immediately active.
    const startsAt = new Date(Date.now() + 15 * 60_000);
    const endsAt = new Date(startsAt.getTime() + 90 * 60_000);
    const createMainRes = await request.post(`${BASE_URL}/api/v1/admin/events`, {
      headers: adminAuth.headers,
      data: {
        title: `SSE Main Event ${Date.now().toString(36)}`,
        description: 'System-wide SSE integration E2E event.',
        starts_at: startsAt.toISOString(),
        ends_at: endsAt.toISOString(),
        timezone: 'Asia/Ho_Chi_Minh',
        location: {
          type: 'in_person',
          venue_name: 'FCAJ SSE Theater',
          venue_address: 'Da Nang',
          online_url: null,
        },
        capacity: 40,
        registration_closes_at: null,
        speaker_applications_enabled: true,
        speaker_application_closes_at: null,
        speaker_materials_closes_at: null,
        max_speakers: 5,
      },
    });
    expect(createMainRes.ok()).toBeTruthy();
    const mainEvent = (await createMainRes.json()) as { id: string; title: string };
    expect(
      (
        await request.post(`${BASE_URL}/api/v1/admin/events/${mainEvent.id}/publish`, {
          headers: adminAuth.headers,
        })
      ).ok(),
    ).toBeTruthy();

    const adminCtx = await browser.newContext();
    const attendeeCtx = await browser.newContext();
    const speakerCtx = await browser.newContext();
    const publicCtx = await browser.newContext();

    const adminPage = await adminCtx.newPage();
    const attendeePage = await attendeeCtx.newPage();
    const speakerPage = await speakerCtx.newPage();
    const publicPage = await publicCtx.newPage();

    await Promise.all([
      attachCspAndErrorGuards(adminPage),
      attachCspAndErrorGuards(attendeePage),
      attachCspAndErrorGuards(speakerPage),
      attachCspAndErrorGuards(publicPage),
    ]);

    try {
      await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
      await loginViaUi(attendeePage, attendeeCreds.email, attendeeCreds.password);
      await loginViaUi(speakerPage, speakerCreds.email, speakerCreds.password);

      // Flow 5: Public discovery page receives newly published event without reload.
      await gotoAndWaitForSse(publicPage, `${BASE_URL}/events`);
      const publishedTitle = `SSE Newly Published ${Date.now().toString(36)}`;
      await apiCreateAndPublishEvent(request, adminAuth, { title: publishedTitle, capacity: 15 });
      await expect(publicPage.getByText(publishedTitle).first()).toBeVisible({ timeout: 10_000 });

      // Flow 1 & 2: Admin watches registrations queue -> Attendee registers -> Admin sees -> Approves -> Attendee sees Registered without reload.
      await gotoAndWaitForSse(adminPage, `${BASE_URL}/admin/registrations?event_id=${mainEvent.id}`);
      await expect(adminPage.getByRole('heading', { name: /Attendee review queue/i })).toBeVisible();

      const regRes = await request.post(`${BASE_URL}/api/v1/events/${mainEvent.id}/registrations`, {
        headers: attendeeAuth.headers,
        data: { reason: 'E2E SSE cross-role approval flow verification request.' },
      });
      expect(regRes.ok()).toBeTruthy();
      const reg = (await regRes.json()) as { id: string };

      await expect(adminPage.getByText('Lan Realtime Attendee').first()).toBeVisible({ timeout: 10_000 });

      await gotoAndWaitForSse(attendeePage, `${BASE_URL}/me/events/${mainEvent.id}`);
      await expect(attendeePage.getByText(/Pending review/i).first()).toBeVisible();

      const approveRegRes = await request.post(
        `${BASE_URL}/api/v1/admin/registrations/${reg.id}/approve`,
        { headers: adminAuth.headers, data: {} },
      );
      expect(approveRegRes.ok()).toBeTruthy();
      await expect(attendeePage.getByText(/Registered/i).first()).toBeVisible({
        timeout: 10_000,
      });

      // Flow 3 & 4: Reviewer watches review queue -> Speaker 1 submits -> Reviewer rejects -> Speaker sees rejection + reason without reload.
      await gotoAndWaitForSse(adminPage, `${BASE_URL}/admin/review?event_id=${mainEvent.id}`);
      await expect(adminPage.getByRole('heading', { name: /Speaker review queue/i })).toBeVisible();
      const subRes = await request.post(
        `${BASE_URL}/api/v1/events/${mainEvent.id}/speaker-submissions`,
        {
          headers: speakerAuth.headers,
          data: {
            topic_title: 'Realtime Rust SSE Architectures',
            topic_description:
              'Deep dive into Tokio broadcast invalidation patterns with PostgreSQL.',
            tags: ['rust', 'sse'],
            estimated_duration_minutes: 30,
          },
        },
      );
      expect(subRes.ok()).toBeTruthy();
      const submission = (await subRes.json()) as { id: string };

      await expect(adminPage.getByText('Realtime Rust SSE Architectures').first()).toBeVisible({
        timeout: 10_000,
      });

      await gotoAndWaitForSse(speakerPage, `${BASE_URL}/me/submissions/${submission.id}`);
      await expect(speakerPage.getByText('Realtime Rust SSE Architectures').first()).toBeVisible();

      const rejectRes = await request.post(
        `${BASE_URL}/api/v1/admin/speaker-submissions/${submission.id}/reject`,
        {
          headers: adminAuth.headers,
          data: { review_note: 'Please narrow scope to SSE invalidation design.' },
        },
      );
      expect(rejectRes.ok()).toBeTruthy();
      await expect(speakerPage.getByText('Rejected').first()).toBeVisible({ timeout: 10_000 });
      await expect(
        speakerPage.getByText('Please narrow scope to SSE invalidation design.').first(),
      ).toBeVisible({ timeout: 10_000 });

      // Prepare Speaker 2 approved talk + uploaded PDF slide before testing live propagation (Flows 9 & 10).
      const subTwoRes = await request.post(
        `${BASE_URL}/api/v1/events/${mainEvent.id}/speaker-submissions`,
        {
          headers: speakerTwoAuth.headers,
          data: {
            topic_title: 'Production SSE Proxy Configuration',
            topic_description: 'Nginx and Cloudflare buffering configuration for event streams.',
            tags: ['nginx', 'sse'],
            estimated_duration_minutes: 25,
            speaker_share_slides: true,
          },
        },
      );
      expect(subTwoRes.ok()).toBeTruthy();
      const subTwo = (await subTwoRes.json()) as { id: string };
      expect(
        (
          await request.post(
            `${BASE_URL}/api/v1/admin/speaker-submissions/${subTwo.id}/approve`,
            { headers: adminAuth.headers, data: {} },
          )
        ).ok(),
      ).toBeTruthy();

      // Upload a minimal PDF slide as Speaker 2 and complete upload.
      const pdfPayload = Buffer.from('%PDF-1.4\n%%EOF\n');
      const initUploadRes = await request.post(
        `${BASE_URL}/api/v1/me/speaker-submissions/${subTwo.id}/files`,
        {
          headers: speakerTwoAuth.headers,
          data: {
            filename: 'sse-slides.pdf',
            content_type: 'application/pdf',
            size_bytes: pdfPayload.byteLength,
          },
        },
      );
      expect(initUploadRes.ok()).toBeTruthy();
      const initUpload = (await initUploadRes.json()) as {
        file: { id: string };
        upload: { url: string; headers: Record<string, string> };
      };
      const putRes = await request.put(initUpload.upload.url, {
        headers: initUpload.upload.headers,
        data: pdfPayload,
      });
      expect(putRes.ok()).toBeTruthy();
      const completeRes = await request.post(
        `${BASE_URL}/api/v1/me/speaker-submissions/${subTwo.id}/files/${initUpload.file.id}/complete`,
        { headers: speakerTwoAuth.headers, data: {} },
      );
      expect(completeRes.ok()).toBeTruthy();

      // Flow 7 & 8: Live Q&A and Organizer Announcement update without reload.
      await gotoAndWaitForSse(attendeePage, `${BASE_URL}/events/${mainEvent.id}`);
      await gotoAndWaitForSse(adminPage, `${BASE_URL}/admin/events/${mainEvent.id}?tab=live`);

      const qaRes = await request.post(`${BASE_URL}/api/v1/events/${mainEvent.id}/questions`, {
        headers: attendeeAuth.headers,
        data: { body: 'How does Tokio broadcast handle slow SSE subscribers?', is_anonymous: false },
      });
      expect(qaRes.ok()).toBeTruthy();
      await expect(
        adminPage.getByText('How does Tokio broadcast handle slow SSE subscribers?').first(),
      ).toBeVisible({ timeout: 10_000 });

      const annRes = await request.post(
        `${BASE_URL}/api/v1/admin/events/${mainEvent.id}/announcements`,
        {
          headers: adminAuth.headers,
          data: {
            audience: 'confirmed_attendees',
            subject: 'Workshop Room Changed to Hall B',
            body_markdown: 'Doors open 15 minutes early for seating in Hall B.',
            send_email: false,
          },
        },
      );
      expect(annRes.ok()).toBeTruthy();
      await expect(attendeePage.getByText('Workshop Room Changed to Hall B').first()).toBeVisible({
        timeout: 10_000,
      });

      // Flow 9 & 10: Admin approves slides + publishes recording URL & curated resource while pages stay open -> no reload needed.
      await gotoAndWaitForSse(publicPage, `${BASE_URL}/resources?event_id=${mainEvent.id}`);

      const recRes = await request.patch(
        `${BASE_URL}/api/v1/admin/speaker-submissions/${subTwo.id}/schedule`,
        {
          headers: adminAuth.headers,
          data: {
            admin_share_slides_approved: true,
            recording_url: 'https://video.example.test/sse-recording',
            repo_url: 'https://github.com/example/sse-demo',
          },
        },
      );
      expect(recRes.ok()).toBeTruthy();
      await expect(
        attendeePage.getByRole('link', { name: /Recording/i }).first(),
      ).toBeVisible({ timeout: 10_000 });

      const resCreate = await request.post(`${BASE_URL}/api/v1/admin/resources`, {
        headers: adminAuth.headers,
        data: {
          title: 'SSE Architecture Recording',
          description: 'Recorded walkthrough of SSE architecture and ETag fallback.',
          resource_kind: 'external_link',
          url: 'https://video.example.test/sse-recording',
          tags: ['sse'],
          event_id: mainEvent.id,
        },
      });
      expect(resCreate.ok()).toBeTruthy();
      await expect(publicPage.getByText('SSE Architecture Recording').first()).toBeVisible({
        timeout: 10_000,
      });

      // Flow 6: Check-in updates organizer event view stats without reload.
      await gotoAndWaitForSse(adminPage, `${BASE_URL}/admin/events/${mainEvent.id}?tab=attendees`);
      const ticketRes = await request.get(
        `${BASE_URL}/api/v1/me/participations/${reg.id}/ticket`,
        { headers: attendeeAuth.headers },
      );
      expect(ticketRes.ok()).toBeTruthy();
      const ticket = (await ticketRes.json()) as { ticket_id: string };

      const checkInRes = await request.post(
        `${BASE_URL}/api/v1/admin/events/${mainEvent.id}/check-ins`,
        {
          headers: adminAuth.headers,
          data: { method: 'manual', ticket_id: ticket.ticket_id },
        },
      );
      expect(checkInRes.ok()).toBeTruthy();
      await expect(adminPage.getByText(/Checked in: 1 \/|Checked in/i).first()).toBeVisible({
        timeout: 10_000,
      });

      // Flow 11: Centralized Feature Flags live kill-switch + UI filter state preservation.
      await gotoAndWaitForSse(publicPage, `${BASE_URL}/events`);
      const searchBox = publicPage.getByRole('searchbox').first();
      if (await searchBox.isVisible()) {
        await searchBox.fill('preserve-unsaved-filter');
      }

      await adminPage.goto(`${BASE_URL}/admin/settings`);
      const globalSwitch = adminPage.getByRole('switch', { name: /Enable Realtime Updates/i });
      await expect(globalSwitch).toBeChecked();

      await globalSwitch.click();
      await expect(
        adminPage.getByText(/Global Realtime is currently disabled/i),
      ).toBeVisible({ timeout: 10_000 });

      const configRes = await request.get(`${BASE_URL}/api/v1/config/realtime`);
      expect(configRes.ok()).toBeTruthy();
      const cfgJson = (await configRes.json()) as { enabled: boolean };
      expect(cfgJson.enabled).toBe(false);

      if (await searchBox.isVisible()) {
        await expect(searchBox).toHaveValue('preserve-unsaved-filter');
      }

      // Re-enable Global Realtime before exiting cleanly.
      await globalSwitch.click();
      await expect(globalSwitch).toBeChecked({ timeout: 10_000 });

      await Promise.all([
        assertCleanPage(adminPage),
        assertCleanPage(attendeePage),
        assertCleanPage(speakerPage),
        assertCleanPage(publicPage),
      ]);
    } finally {
      await Promise.all([
        adminCtx.close(),
        attendeeCtx.close(),
        speakerCtx.close(),
        publicCtx.close(),
      ]);
    }
  });
});

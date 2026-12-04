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

test.describe('P1-F03 Lucky Draw / Swag Picker E2E', () => {
  test('organizer configures prizes, draws from verified check-ins only, runs zero-PII presentation mode, and enforces roles', async ({
    browser,
    request,
  }) => {
    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const suffix = Date.now().toString(36);
    const eventTitle = `Lucky Draw Summit ${suffix}`;
    const startsAt = new Date(Date.now() + 20 * 60_000);
    const endsAt = new Date(startsAt.getTime() + 120 * 60_000);

    const createEventRes = await request.post('/api/v1/admin/events', {
      headers: adminAuth.headers,
      data: {
        title: eventTitle,
        description: 'E2E Lucky Draw verification meetup.',
        starts_at: startsAt.toISOString(),
        ends_at: endsAt.toISOString(),
        timezone: 'Asia/Ho_Chi_Minh',
        location: {
          type: 'in_person',
          venue_name: 'FPT Complex Da Nang',
          venue_address: 'Ngu Hanh Son, Da Nang',
          online_url: null,
        },
        capacity: 30,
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

    // Two verified attendees will check in; one approved attendee stays unchecked-in.
    const checkedInA = await apiRegisterAndVerify(request, {
      email: uniqueEmail('ld-att-a'),
      name: `Checked In Alpha ${suffix}`,
    });
    const checkedInB = await apiRegisterAndVerify(request, {
      email: uniqueEmail('ld-att-b'),
      name: `Checked In Beta ${suffix}`,
    });
    const notCheckedIn = await apiRegisterAndVerify(request, {
      email: uniqueEmail('ld-noshow'),
      name: `Unchecked Gamma ${suffix}`,
    });
    const coOrg = await apiRegisterAndVerify(request, {
      email: uniqueEmail('ld-coorg'),
      name: `CoOrganizer ${suffix}`,
    });
    const gateScanner = await apiRegisterAndVerify(request, {
      email: uniqueEmail('ld-scanner'),
      name: `Scanner ${suffix}`,
    });

    for (const attendee of [checkedInA, checkedInB, notCheckedIn]) {
      const attAuth = await apiLogin(request, attendee.email, attendee.password);
      const regRes = await request.post(`/api/v1/events/${eventId}/registrations`, {
        headers: attAuth.headers,
        data: { reason: 'Attending lucky draw verification meetup.' },
      });
      expect(regRes.ok()).toBeTruthy();
      const regId = ((await regRes.json()) as { id: string }).id;

      const approveRes = await request.post(`/api/v1/admin/registrations/${regId}/approve`, {
        headers: adminAuth.headers,
        data: {},
      });
      expect(approveRes.ok()).toBeTruthy();

      if (attendee !== notCheckedIn) {
        const ticketRes = await request.get(`/api/v1/me/participations/${regId}/ticket`, {
          headers: attAuth.headers,
        });
        expect(ticketRes.ok()).toBeTruthy();
        const ticketId = ((await ticketRes.json()) as { ticket_id: string }).ticket_id;

        const checkInRes = await request.post(`/api/v1/admin/events/${eventId}/check-ins`, {
          headers: adminAuth.headers,
          data: { method: 'manual', ticket_id: ticketId },
        });
        expect(checkInRes.status()).toBe(201);
      }
    }

    // Assign co_organizer & check_in_staff.
    const coOrgSession = await apiLogin(request, coOrg.email, coOrg.password);
    const gateScannerSession = await apiLogin(request, gateScanner.email, gateScanner.password);
    for (const [userId, role] of [
      [coOrgSession.userId, 'co_organizer'],
      [gateScannerSession.userId, 'check_in_staff'],
    ] as const) {
      const assignRes = await request.post(`/api/v1/admin/events/${eventId}/staff`, {
        headers: adminAuth.headers,
        data: { user_id: userId, staff_role: role },
      });
      expect(assignRes.ok()).toBeTruthy();
    }

    const adminContext = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const coOrgContext = await browser.newContext({
      viewport: { width: 1440, height: 900 },
      reducedMotion: 'reduce',
    });
    const scannerContext = await browser.newContext({ viewport: { width: 1280, height: 800 } });

    try {
      const adminPage = await adminContext.newPage();
      const coOrgPage = await coOrgContext.newPage();
      const scannerPage = await scannerContext.newPage();
      await Promise.all([
        attachCspAndErrorGuards(adminPage),
        attachCspAndErrorGuards(coOrgPage),
        attachCspAndErrorGuards(scannerPage),
      ]);

      // 1. Admin opens Lucky Draw tab, verifies readiness metrics & creates prize.
      await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
      await adminPage.goto(`/admin/events/${eventId}?tab=lucky-draw`);
      await expect(adminPage.getByRole('heading', { name: 'Lucky Draw & Swag Picker' })).toBeVisible();
      await expect(adminPage.getByText('2', { exact: true }).first()).toBeVisible();

      await adminPage.getByRole('button', { name: 'Add prize' }).click();
      await adminPage.getByLabel(/Prize title/i).fill('FCAJ Swag Backpack');
      await adminPage.getByRole('button', { name: 'Create prize' }).click();
      await expect(adminPage.getByRole('heading', { name: 'FCAJ Swag Backpack' })).toBeVisible();

      // Check tab responsiveness across 375px, 768px, 1440px without CSP violations.
      for (const width of [375, 768, 1440]) {
        await adminPage.setViewportSize({ width, height: 844 });
        await assertNoHorizontalOverflow(adminPage, `lucky-draw-tab-${width}px`);
      }
      await assertCleanPage(adminPage, 'admin-lucky-draw-tab');

      // 2. Co-organizer launches Presentation Mode (reduced-motion enabled), zero admin nav, zero PII.
      await loginViaUi(coOrgPage, coOrg.email, coOrg.password);
      await coOrgPage.goto(`/admin/events/${eventId}/lucky-draw/present`);
      await expect(coOrgPage.getByRole('heading', { name: eventTitle })).toBeVisible();
      await expect(coOrgPage.getByText('Eligible checked-in pool: 2')).toBeVisible();
      await expect(coOrgPage.getByRole('navigation', { name: 'Primary' })).toHaveCount(0);

      // Draw Round #1 via Space shortcut -> one of checkedInA / checkedInB wins, NEVER notCheckedIn.
      await coOrgPage.keyboard.press('Space');
      await expect(
        coOrgPage.getByRole('article').getByText(/Checked In (Alpha|Beta) /),
      ).toBeVisible();
      const stageTextRound1 = await coOrgPage.locator('main').innerText();
      expect(stageTextRound1).not.toContain(notCheckedIn.name);
      expect(stageTextRound1).not.toContain('@');
      await expect(coOrgPage.getByText(/Ticket …[A-Z0-9]{4}/)).toBeVisible();

      // Press R to mark absent and draw replacement -> the OTHER checked-in attendee wins!
      await coOrgPage.keyboard.press('r');
      await expect(coOrgPage.getByText('Round #2')).toBeVisible();
      const stageTextRound2 = await coOrgPage.locator('main').innerText();
      expect(stageTextRound2).not.toContain(notCheckedIn.name);
      expect(stageTextRound2).not.toContain('@');

      for (const width of [375, 768, 1440]) {
        await coOrgPage.setViewportSize({ width, height: 844 });
        await assertNoHorizontalOverflow(coOrgPage, `lucky-draw-present-${width}px`);
      }
      await assertCleanPage(coOrgPage, 'co-org-lucky-draw-present');

      // 3. check_in_staff cannot access Lucky Draw API or Presentation Mode (403).
      await loginViaUi(scannerPage, gateScanner.email, gateScanner.password);
      const scannerApiRes = await scannerContext.request.get(
        `/api/v1/admin/events/${eventId}/lucky-draw`,
      );
      expect(scannerApiRes.status()).toBe(403);
      await scannerPage.goto(`/admin/events/${eventId}/lucky-draw/present`);
      await expect(scannerPage.getByRole('heading', { name: eventTitle })).toHaveCount(0);
    } finally {
      await adminContext.close();
      await coOrgContext.close();
      await scannerContext.close();
    }
  });
});

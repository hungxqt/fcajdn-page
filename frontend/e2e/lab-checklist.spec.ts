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

test.describe('P2-F03 Pre-Event Lab / Setup Checklist E2E', () => {
  test('organizer configures checklist & template, confirmed attendee completes steps with persistence, readiness updates, and CSP/a11y hold', async ({
    browser,
    request,
  }) => {
    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const suffix = Date.now().toString(36);
    const eventTitle = `Serverless Workshop ${suffix}`;
    const startsAt = new Date(Date.now() + 2 * 24 * 60 * 60_000);
    const endsAt = new Date(startsAt.getTime() + 3 * 60 * 60_000);

    const createEventRes = await request.post('/api/v1/admin/events', {
      headers: adminAuth.headers,
      data: {
        title: eventTitle,
        description: 'Hands-on AWS serverless workshop.',
        starts_at: startsAt.toISOString(),
        ends_at: endsAt.toISOString(),
        timezone: 'Asia/Ho_Chi_Minh',
        location: {
          type: 'in_person',
          venue_name: 'FPT Complex Da Nang',
          venue_address: 'Ngu Hanh Son, Da Nang',
          online_url: null,
        },
        capacity: 40,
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

    const attendee = await apiRegisterAndVerify(request, {
      email: uniqueEmail('lab-att'),
      name: `Lab Attendee ${suffix}`,
    });
    const coOrg = await apiRegisterAndVerify(request, {
      email: uniqueEmail('lab-coorg'),
      name: `Lab CoOrg ${suffix}`,
    });
    const gateStaff = await apiRegisterAndVerify(request, {
      email: uniqueEmail('lab-staff'),
      name: `Lab Staff ${suffix}`,
    });

    // Register and approve attendee.
    const attSession = await apiLogin(request, attendee.email, attendee.password);
    const regRes = await request.post(`/api/v1/events/${eventId}/registrations`, {
      headers: attSession.headers,
      data: { reason: 'Looking forward to building with AWS SAM.' },
    });
    expect(regRes.status()).toBe(201);
    const regId = ((await regRes.json()) as { id: string }).id;

    const approveRes = await request.post(`/api/v1/admin/registrations/${regId}/approve`, {
      headers: adminAuth.headers,
      data: {},
    });
    expect(approveRes.ok()).toBeTruthy();

    // Assign co_organizer & check_in_staff.
    const coOrgSession = await apiLogin(request, coOrg.email, coOrg.password);
    const staffSession = await apiLogin(request, gateStaff.email, gateStaff.password);
    for (const [userId, role] of [
      [coOrgSession.userId, 'co_organizer'],
      [staffSession.userId, 'check_in_staff'],
    ] as const) {
      const assignRes = await request.post(`/api/v1/admin/events/${eventId}/staff`, {
        headers: adminAuth.headers,
        data: { user_id: userId, staff_role: role },
      });
      expect(assignRes.ok()).toBeTruthy();
    }

    const coOrgContext = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const attendeeContext = await browser.newContext({ viewport: { width: 1440, height: 900 } });

    try {
      const coOrgPage = await coOrgContext.newPage();
      const attendeePage = await attendeeContext.newPage();
      await Promise.all([
        attachCspAndErrorGuards(coOrgPage),
        attachCspAndErrorGuards(attendeePage),
      ]);

      // 1. Co-organizer configures lab checklist steps and saves a reusable template.
      await loginViaUi(coOrgPage, coOrg.email, coOrg.password);
      await coOrgPage.goto(`/admin/events/${eventId}?tab=lab-checklist`);
      await expect(
        coOrgPage.getByRole('heading', { name: 'Attendee lab readiness' }),
      ).toBeVisible();

      await coOrgPage.getByRole('button', { name: /Add step/i }).click();
      await coOrgPage.getByLabel(/Step title/i).fill('Install AWS CLI v2');
      await coOrgPage
        .getByLabel(/Reference URL/i)
        .fill('https://docs.aws.amazon.com/cli');
      await coOrgPage.getByLabel(/Est\. min/i).fill('15');
      await coOrgPage.getByRole('button', { name: 'Save lab checklist' }).click();
      await expect(coOrgPage.getByText(/checklist saved/i)).toBeVisible();

      await coOrgPage.getByRole('button', { name: 'Save as template' }).click();
      await coOrgPage.getByLabel(/Template name/i).fill(`AWS Workshop ${suffix}`);
      await coOrgPage.getByRole('button', { name: 'Save template' }).click();
      await expect(coOrgPage.getByText(/Saved reusable template/i)).toBeVisible();

      for (const width of [375, 768, 1440]) {
        await coOrgPage.setViewportSize({ width, height: 844 });
        await assertNoHorizontalOverflow(coOrgPage, `admin-lab-checklist-${width}px`);
      }
      await assertCleanPage(coOrgPage, 'admin-lab-checklist-tab');

      // 2. Public event page shows read-only prerequisites preview (zero checkboxes).
      await attendeePage.goto(`/events/${eventId}`);
      await expect(
        attendeePage.getByRole('heading', { name: 'Workshop prerequisites' }),
      ).toBeVisible();
      await expect(attendeePage.getByText('Install AWS CLI v2')).toBeVisible();
      await expect(attendeePage.getByRole('checkbox')).toHaveCount(0);

      // 3. Confirmed attendee logs in, navigates to #lab-checklist, checks step, and reloads.
      await loginViaUi(attendeePage, attendee.email, attendee.password);
      await attendeePage.goto(`/me/events/${eventId}#lab-checklist`);
      await expect(
        attendeePage.getByRole('heading', { name: 'Pre-event lab checklist' }),
      ).toBeVisible();

      const itemCheckbox = attendeePage.getByRole('checkbox', { name: /Install AWS CLI v2/ });
      // The UI updates before the save finishes; reload only after the PUT has answered.
      const progressSaved = attendeePage.waitForResponse(
        (res) => res.request().method() === 'PUT' && res.url().includes('/lab-checklist/items/') && res.url().endsWith('/progress'),
      );
      await itemCheckbox.click();
      expect((await progressSaved).ok()).toBeTruthy();
      await expect(attendeePage.getByText('All required setup complete!')).toBeVisible();

      await attendeePage.reload();
      await expect(attendeePage.getByText('All required setup complete!')).toBeVisible();
      await expect(
        attendeePage.getByRole('checkbox', { name: /Install AWS CLI v2/ }),
      ).toHaveAttribute('aria-checked', 'true');

      for (const width of [375, 768, 1440]) {
        await attendeePage.setViewportSize({ width, height: 844 });
        await assertNoHorizontalOverflow(attendeePage, `attendee-lab-checklist-${width}px`);
      }
      await assertCleanPage(attendeePage, 'attendee-lab-checklist');

      // 4. Co-organizer refreshes admin tab and sees 100% readiness.
      await coOrgPage.setViewportSize({ width: 1440, height: 900 });
      await coOrgPage.reload();
      await expect(coOrgPage.getByText('(100%)').first()).toBeVisible();
      await expect(coOrgPage.getByText('1 / 1 (100%)')).toBeVisible();

      // 5. check_in_staff is denied access to admin lab checklist endpoint.
      const deniedRes = await request.get(`/api/v1/admin/events/${eventId}/lab-checklist`, {
        headers: staffSession.headers,
      });
      expect(deniedRes.status()).toBe(403);
    } finally {
      await coOrgContext.close();
      await attendeeContext.close();
    }
  });
});

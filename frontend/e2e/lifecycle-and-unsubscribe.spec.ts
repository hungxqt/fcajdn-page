import { expect, test } from '@playwright/test';
import {
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  E2E_USER_PASSWORD,
  apiCompleteApplicantProfile,
  apiLogin,
  assertCleanPage,
  attachCspAndErrorGuards,
  extractListUnsubscribeUri,
  extractVerificationPath,
  fillDateTime,
  getHeaderValues,
  loginViaUi,
  uniqueEmail,
  waitForMailpitMessage,
} from './helpers';

test.describe('Full user lifecycle & RFC 8058 one-click unsubscribe (V76, Q15)', () => {
  test('admin publish, register -> Mailpit verify -> apply -> approve -> QR check-in -> RFC 8058 unsubscribe', async ({
    browser,
    request,
  }) => {
    test.setTimeout(90_000);

    const adminCtx = await browser.newContext();
    const userACtx = await browser.newContext();
    const userBCtx = await browser.newContext();

    const adminPage = await adminCtx.newPage();
    const userAPage = await userACtx.newPage();
    const userBPage = await userBCtx.newPage();

    await Promise.all([
      attachCspAndErrorGuards(adminPage),
      attachCspAndErrorGuards(userAPage),
      attachCspAndErrorGuards(userBPage),
    ]);

    try {
      // Step A: Admin logs in, creates a capacity=1 event starting in +90m (check-in window open), and publishes it.
      await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
      await adminPage.goto('/admin/events/new');

      const event1Title = `E2E Lifecycle Event ${Date.now()}`;
      const startsAt = new Date(Date.now() + 90 * 60_000);
      const endsAt = new Date(startsAt.getTime() + 90 * 60_000);

      await adminPage.locator('#ev-title').fill(event1Title);
      await adminPage
        .locator('#ev-description')
        .fill('End-to-end lifecycle verification event with capacity 1 and open check-in.');
      await fillDateTime(adminPage, 'ev-starts-at', startsAt);
      await fillDateTime(adminPage, 'ev-ends-at', endsAt);
      await adminPage.locator('#ev-capacity').fill('1');
      await adminPage.locator('#ev-venue-name').fill('FCAJ Main Hall');
      await adminPage.getByRole('button', { name: 'Create event draft' }).click();

      await adminPage.waitForURL(/\/admin\/events\/[0-9a-f-]+$/);
      const event1Id = adminPage.url().split('/').pop()!;
      await adminPage.getByRole('button', { name: 'Publish' }).click();
      await adminPage.getByRole('button', { name: 'Confirm publish' }).click();
      await expect(adminPage.locator('[data-slot="badge"]', { hasText: 'Published' }).first()).toBeVisible();
      await assertCleanPage(adminPage, 'admin-create-publish-event1');

      // Step B: User A registers via UI with event_published subscription checked, verifies via Mailpit, logs in, and applies.
      const userAEmail = uniqueEmail('e2e-user-a');
      await userAPage.goto('/register');
      await userAPage.locator('#reg-name').fill('E2E Attendee A');
      await userAPage.locator('#reg-email').fill(userAEmail);
      await userAPage.locator('#reg-password').fill(E2E_USER_PASSWORD);
      await userAPage
        .getByLabel('Receive email notifications when new events are published')
        .check();
      await userAPage.getByRole('button', { name: 'Register' }).click();
      await expect(userAPage.getByText('Check your inbox')).toBeVisible();

      const userAVerifyMail = await waitForMailpitMessage(request, userAEmail, {
        predicate: (msg) => /\/verify-email\?token=/.test(`${msg.Text}\n${msg.HTML}`),
      });
      await userAPage.goto(extractVerificationPath(userAVerifyMail.message));
      await expect(
        userAPage.getByText('Your email has been verified. You can now sign in.'),
      ).toBeVisible();

      const userASession = await apiLogin(request, userAEmail, E2E_USER_PASSWORD);
      await apiCompleteApplicantProfile(userASession);

      await loginViaUi(userAPage, userAEmail, E2E_USER_PASSWORD);
      await userAPage.goto(`/events/${event1Id}`);
      await userAPage.getByRole('button', { name: 'Apply to attend' }).first().click();
      await userAPage
        .locator('#registration-reason')
        .fill('Joining first event to verify registration, QR ticket, and check-in.');
      await userAPage.locator('#registration-apply-form').evaluate((form: HTMLFormElement) => {
        form.requestSubmit();
      });
      await expect(
        userAPage.getByText(/Pending review/i).first(),
      ).toBeVisible();
      await assertCleanPage(userAPage, 'user-a-register-verify-apply');

      // Step C: Admin approves User A (fills capacity 1/1), then User B registers, verifies, and applies to curated queue.
      await adminPage.goto(`/admin/registrations?event_id=${encodeURIComponent(event1Id)}&status=pending`);
      const userARow = adminPage.locator('tr', { hasText: userAEmail });
      await expect(userARow).toBeVisible();
      const approvalRequests: string[] = [];
      adminPage.on('request', (req) => {
        const path = new URL(req.url()).pathname;
        if (req.method() === 'POST' && /^\/api\/v1\/admin\/registrations\/[^/]+\/approve$/.test(path)) {
          approvalRequests.push(path);
        }
      });
      await userARow.getByRole('button', { name: 'Review application from E2E Attendee A' }).click();
      const applicant = adminPage.getByRole('complementary', { name: 'Applicant E2E Attendee A', exact: true });
      await expect(applicant.getByText(userAEmail, { exact: true })).toBeVisible();
      await expect(adminPage.getByText('Awaiting manual review')).toBeVisible();
      expect(approvalRequests).toHaveLength(0);
      const registrationPath = new URL(adminPage.url()).pathname.replace('/admin/', '/api/v1/admin/');
      await adminPage.getByRole('button', { name: 'Approve application', exact: true }).click();
      await expect(adminPage.getByText(/Attendance application approved/)).toBeVisible();
      expect(approvalRequests).toEqual([`${registrationPath}/approve`]);

      const userBEmail = uniqueEmail('e2e-user-b');
      await userBPage.goto('/register');
      await userBPage.locator('#reg-name').fill('E2E Applicant B');
      await userBPage.locator('#reg-email').fill(userBEmail);
      await userBPage.locator('#reg-password').fill(E2E_USER_PASSWORD);
      await userBPage.getByRole('button', { name: 'Register' }).click();
      await expect(userBPage.getByText('Check your inbox')).toBeVisible();

      const userBVerifyMail = await waitForMailpitMessage(request, userBEmail, {
        predicate: (msg) => /\/verify-email\?token=/.test(`${msg.Text}\n${msg.HTML}`),
      });
      await userBPage.goto(extractVerificationPath(userBVerifyMail.message));
      await expect(
        userBPage.getByText('Your email has been verified. You can now sign in.'),
      ).toBeVisible();

      const userBSession = await apiLogin(request, userBEmail, E2E_USER_PASSWORD);
      await apiCompleteApplicantProfile(userBSession);

      await loginViaUi(userBPage, userBEmail, E2E_USER_PASSWORD);
      await userBPage.goto(`/events/${event1Id}`);
      await userBPage.getByRole('button', { name: 'Apply to attend' }).first().click();
      await userBPage
        .locator('#registration-reason')
        .fill('Applying under curated registration review to verify pending status.');
      await userBPage.locator('#registration-apply-form').evaluate((form: HTMLFormElement) => {
        form.requestSubmit();
      });
      await expect(userBPage.getByText(/Pending review/i).first()).toBeVisible();

      await userBPage.goto('/me');
      await expect(userBPage.getByRole('link', { name: event1Title, exact: true })).toBeVisible();
      await expect(userBPage.getByText(/Pending review/i).first()).toBeVisible();

      await adminPage.goto(`/admin/registrations?event_id=${encodeURIComponent(event1Id)}&status=pending`);
      await expect(adminPage.getByText(userBEmail)).toBeVisible();
      await assertCleanPage(userBPage, 'user-b-pending-curated');

      // Step D: User A opens QR ticket, Admin checks User A in via manual ticket ID, User A sees attendance recorded.
      await userAPage.goto('/me');
      await expect(userAPage.getByRole('link', { name: event1Title, exact: true })).toBeVisible();
      await userAPage.getByRole('link', { name: /Open QR ticket|Show ticket/i }).first().click();
      await userAPage.waitForURL(new RegExp(`/me/events/${event1Id}(#ticket)?$`));
      await expect(userAPage.getByRole('img', { name: /Ticket QR code/i })).toBeVisible();
      const ticketCode = (
        await userAPage.locator('code[aria-label^="Ticket code "]').innerText()
      ).trim();
      expect(ticketCode.length).toBeGreaterThanOrEqual(20);

      await adminPage.goto(`/admin/check-in?event_id=${encodeURIComponent(event1Id)}`);
      await adminPage.locator('#manual-ticket-id').fill(ticketCode);
      await adminPage
        .locator('form', { has: adminPage.locator('#manual-ticket-id') })
        .locator('button[type="submit"]')
        .click();
      await expect(
        adminPage.locator('section[role="status"]', { hasText: 'Check-in successful' }),
      ).toBeVisible();

      await userAPage.reload();
      await expect(userAPage.getByText(/Checked in/i).first()).toBeVisible();
      await assertCleanPage(userAPage, 'user-a-ticket-checked-in');

      // Step E: Admin publishes a second event -> User A receives event_published with RFC 8058 headers -> unauthenticated POST unsubscribes User A.
      await adminPage.goto('/admin/events/new');
      const event2Title = `E2E Unsubscribe Announcement ${Date.now()}`;
      const start2 = new Date(Date.now() + 24 * 60 * 60_000);
      const end2 = new Date(start2.getTime() + 2 * 60 * 60_000);

      await adminPage.locator('#ev-title').fill(event2Title);
      await adminPage
        .locator('#ev-description')
        .fill('Second event published to trigger live RFC 8058 List-Unsubscribe email delivery.');
      await fillDateTime(adminPage, 'ev-starts-at', start2);
      await fillDateTime(adminPage, 'ev-ends-at', end2);
      await adminPage.locator('#ev-capacity').fill('10');
      await adminPage.locator('#ev-venue-name').fill('FCAJ Hall B');
      await adminPage.getByRole('button', { name: 'Create event draft' }).click();

      await adminPage.waitForURL(/\/admin\/events\/[0-9a-f-]+$/);
      await adminPage.getByRole('button', { name: 'Publish' }).click();
      await adminPage.getByRole('button', { name: 'Confirm publish' }).click();
      await expect(adminPage.locator('[data-slot="badge"]', { hasText: 'Published' }).first()).toBeVisible();

      const announcementMail = await waitForMailpitMessage(request, userAEmail, {
        timeoutMs: 30_000,
        predicate: (msg, hdrs) =>
          getHeaderValues(hdrs, 'List-Unsubscribe').length > 0 &&
          `${msg.Subject}\n${msg.Text}\n${msg.HTML}`.includes(event2Title),
      });

      const listUnsubscribePost = getHeaderValues(announcementMail.headers, 'List-Unsubscribe-Post');
      expect(listUnsubscribePost).toContain('List-Unsubscribe=One-Click');

      const unsubscribeUri = extractListUnsubscribeUri(announcementMail.headers);
      expect(unsubscribeUri).toContain('/api/v1/notification-preferences/unsubscribe-one-click?token=');

      const unsubResponse = await request.post(unsubscribeUri, {
        form: {
          'List-Unsubscribe': 'One-Click',
        },
      });
      expect(unsubResponse.status()).toBe(200);
      const unsubBody = (await unsubResponse.json()) as { type: string; email_enabled: boolean };
      expect(unsubBody).toEqual({
        type: 'event_published',
        email_enabled: false,
      });

      await userAPage.goto('/settings/notifications');
      await expect(
        userAPage
          .locator('[data-slot="card"]', { hasText: 'New event notifications' })
          .getByText('Off', { exact: true }),
      ).toBeVisible();
      await assertCleanPage(userAPage, 'user-a-settings-notifications-after-one-click');
    } finally {
      await Promise.all([adminCtx.close(), userACtx.close(), userBCtx.close()]);
    }
  });
});

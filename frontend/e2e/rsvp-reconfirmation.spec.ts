import { expect, test } from '@playwright/test';
import {
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  apiApplyAndApproveMember,
  apiLogin,
  apiRegisterAndVerify,
  assertCleanPage,
  assertNoHorizontalOverflow,
  attachCspAndErrorGuards,
  fillDateTime,
  loginViaUi,
  uniqueEmail,
} from './helpers';

test.describe('P1-F04: RSVP reconfirmation organizer defaults, attendee filters & scanner-safe page', () => {
  test('event form defaults reconfirmation by format, persists policy, exposes attendee filter & renders CSP-clean /rsvp/reconfirm', async ({
    browser,
    request,
  }) => {
    test.setTimeout(90_000);

    const adminCtx = await browser.newContext();
    const attendeeCtx = await browser.newContext();
    const adminPage = await adminCtx.newPage();
    const attendeePage = await attendeeCtx.newPage();

    await Promise.all([
      attachCspAndErrorGuards(adminPage),
      attachCspAndErrorGuards(attendeePage),
    ]);

    try {
      await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
      await adminPage.goto('/admin/events/new');
      const participationOptions = adminPage.locator('summary', { hasText: 'Participation options' });
      await participationOptions.click();

      // In-person defaults RSVP reconfirmation on (48h) with opt-in auto-release off.
      const reconfirmCheckbox = adminPage.locator('#ev-rsvp-reconfirmation-enabled');
      await expect(reconfirmCheckbox).toBeVisible();
      await expect(reconfirmCheckbox).toHaveAttribute('aria-checked', 'true');
      await expect(adminPage.locator('#ev-rsvp-lead-hours')).toHaveValue('48');

      // Switching format to Online auto-disables default RSVP reconfirmation before manual toggle.
      await adminPage.locator('#ev-location-type').selectOption('online');
      await expect(reconfirmCheckbox).toHaveAttribute('aria-checked', 'false');

      // Switching back to Hybrid restores checked default with collapsible auto-release off.
      await adminPage.locator('#ev-location-type').selectOption('hybrid');
      await expect(reconfirmCheckbox).toHaveAttribute('aria-checked', 'true');
      await expect(adminPage.locator('#ev-rsvp-auto-release-enabled')).not.toBeVisible();

      const eventTitle = `E2E RSVP Reconfirmation ${Date.now()}`;
      const startsAt = new Date(Date.now() + 72 * 60 * 60_000);
      const endsAt = new Date(startsAt.getTime() + 2 * 60 * 60_000);

      await adminPage.locator('#ev-location-type').selectOption('in_person');
      await adminPage.locator('#ev-title').fill(eventTitle);
      await adminPage
        .locator('#ev-description')
        .fill('End-to-end check of P1-F04 organizer reconfirmation policy and attendee filters.');
      await fillDateTime(adminPage, 'ev-starts-at', startsAt);
      await fillDateTime(adminPage, 'ev-ends-at', endsAt);
      await adminPage.locator('#ev-capacity').fill('1');
      await adminPage.locator('#ev-venue-name').fill('FCAJ Hall A');
      await adminPage.locator('#ev-rsvp-lead-hours').fill('36');
      await adminPage.getByRole('button', { name: 'Create event draft' }).click();

      await adminPage.waitForURL(/\/admin\/events\/[0-9a-f-]+$/);
      const eventId = adminPage.url().split('/').pop()!;
      await assertCleanPage(adminPage, 'admin-event-created');

      // Edit page preserves saved 36h lead time & allows inspecting collapsible opt-in auto-release.
      await adminPage.goto(`/admin/events/${eventId}/edit`);
      await participationOptions.click();
      await expect(adminPage.locator('#ev-rsvp-lead-hours')).toHaveValue('36');
      await adminPage
        .locator('summary', { hasText: 'Opt-in auto-release' })
        .click();
      await expect(adminPage.locator('#ev-rsvp-auto-release-enabled')).toHaveAttribute(
        'aria-checked',
        'false',
      );
      await assertCleanPage(adminPage, 'admin-event-edit-reconfirmation');

      // Publish event and approve User A while User B stays in pending queue.
      await adminPage.goto(`/admin/events/${eventId}`);
      await adminPage.getByRole('button', { name: 'Publish' }).click();
      await adminPage.getByRole('button', { name: 'Confirm publish' }).click();
      await expect(adminPage.locator('[data-slot="badge"]', { hasText: 'Published' }).first()).toBeVisible();

      const adminSession = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
      const userA = await apiRegisterAndVerify(request, {
        email: uniqueEmail('e2e-rsvp-a'),
        name: 'E2E Reconfirm A',
      });
      const userASession = await apiLogin(request, userA.email, userA.password);
      await apiApplyAndApproveMember(request, adminSession, userASession, eventId);

      // Admin attendees tab exposes the new Reconfirmation filter dropdown cleanly.
      await adminPage.reload();
      const reconfirmSelect = adminPage.locator('#event-attendee-reconfirmation');
      await expect(reconfirmSelect).toBeVisible();
      await expect(reconfirmSelect.locator('option[value="confirmed"]')).toBeAttached();
      await expect(reconfirmSelect.locator('option[value="pending"]')).toBeAttached();
      await expect(reconfirmSelect.locator('option[value="released"]')).toBeAttached();
      await expect(reconfirmSelect.locator('option[value="auto_released"]')).toBeAttached();
      await assertCleanPage(adminPage, 'admin-attendees-reconfirmation-filter');
      await assertNoHorizontalOverflow(adminPage, 'admin-attendees-reconfirmation-filter');

      // Public /rsvp/reconfirm page renders cleanly with CSP checks for both missing and invalid tokens.
      await attendeePage.goto('/rsvp/reconfirm');
      await expect(attendeePage.getByText('Confirm your attendance')).toBeVisible();
      await expect(attendeePage.getByText(/missing its verification code/i)).toBeVisible();
      await assertCleanPage(attendeePage, 'public-rsvp-reconfirm-missing-token');

      await attendeePage.goto('/rsvp/reconfirm?token=invalid-sample-token&intent=confirm');
      await expect(attendeePage.getByText('Link unavailable')).toBeVisible();
      await expect(attendeePage.url()).not.toContain('token=');
      await assertCleanPage(attendeePage, 'public-rsvp-reconfirm-invalid-token');
      await assertNoHorizontalOverflow(attendeePage, 'public-rsvp-reconfirm-invalid-token');
    } finally {
      await Promise.all([adminCtx.close(), attendeeCtx.close()]);
    }
  });
});

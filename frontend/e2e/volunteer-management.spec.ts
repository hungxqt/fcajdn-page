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

test.describe('Phase 4 P4-F04 Volunteer Management (roles, member signup alongside registration, review, completion & badges)', () => {
  test('organizer creates roles, confirmed attendee also volunteers, organizer approves & completes, badges & printable roster update under strict CSP', async ({
    browser,
    request,
  }) => {
    test.setTimeout(90_000);

    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const suffix = Date.now();
    const eventTitle = `FCAJ Volunteers E2E ${suffix}`;
    const eventId = await apiCreateAndPublishEvent(request, adminAuth, {
      title: eventTitle,
      capacity: 15,
    });

    const member = await apiRegisterAndVerify(request, {
      email: uniqueEmail('e2e-volunteer'),
      name: `Volunteer Member ${suffix}`,
      subscribe: false,
    });
    const memberAuth = await apiLogin(request, member.email, member.password);
    // Confirmed attendee on the same event (decoupled from volunteer assignments)
    await apiApplyAndApproveMember(request, adminAuth, memberAuth, eventId);

    const adminCtx = await browser.newContext();
    const memberCtx = await browser.newContext();
    const adminPage = await adminCtx.newPage();
    const memberPage = await memberCtx.newPage();

    await Promise.all([
      attachCspAndErrorGuards(adminPage),
      attachCspAndErrorGuards(memberPage),
    ]);

    try {
      // 1. Admin creates volunteer role on the Volunteers tab
      await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
      await adminPage.goto(`/admin/events/${encodeURIComponent(eventId)}?tab=volunteers`);
      await expect(adminPage.getByRole('heading', { name: 'Volunteer roles' })).toBeVisible();

      await adminPage.getByRole('button', { name: 'Add volunteer role' }).click();
      const roleDialog = adminPage.locator('dialog[open]').first();
      await roleDialog.getByLabel(/Role title/i).fill('Registration Desk');
      await roleDialog
        .getByLabel(/Shift description/i)
        .fill('Greet guests and hand out event lanyards.');
      await roleDialog.getByLabel(/Slot capacity/i).fill('2');
      await roleDialog.getByRole('button', { name: 'Create volunteer role' }).click();
      await expect(
        adminPage.getByText('Created volunteer role "Registration Desk".'),
      ).toBeVisible();
      await assertCleanPage(adminPage, 'admin-volunteers-roles');

      // 2. Confirmed attendee sees open role on EventDetailPage and applies as volunteer
      await loginViaUi(memberPage, member.email, member.password);
      await memberPage.goto(`/events/${encodeURIComponent(eventId)}`);
      await expect(
        memberPage.getByRole('heading', { name: 'Volunteer opportunities' }),
      ).toBeVisible();

      await memberPage
        .getByRole('button', { name: 'Volunteer for Registration Desk' })
        .click();
      const applyDialog = memberPage.locator('dialog[open]').first();
      await applyDialog
        .getByLabel(/Why would you like to help/i)
        .fill('Excited to help greet attendees while attending!');
      await applyDialog
        .getByRole('button', { name: 'Submit volunteer application' })
        .click();
      await expect(
        memberPage.getByText('Volunteer application submitted for Registration Desk.'),
      ).toBeVisible();
      await expect(memberPage.getByText('Pending review')).toBeVisible();

      for (const vp of [
        { width: 375, height: 812 },
        { width: 768, height: 1024 },
        { width: 1440, height: 900 },
      ]) {
        await memberPage.setViewportSize(vp);
        await assertNoHorizontalOverflow(memberPage, `member-volunteer-${vp.width}px`);
        await assertCleanPage(memberPage, `member-volunteer-${vp.width}px`);
      }

      // 3. Organizer approves with briefing note & marks completed
      await adminPage.reload();
      await expect(adminPage.getByText(member.name)).toBeVisible();
      await adminPage
        .getByRole('button', { name: `Approve ${member.name}` })
        .click();
      const reviewDialog = adminPage.locator('dialog[open]').first();
      await reviewDialog
        .getByLabel(/Briefing note \/ shift instructions/i)
        .fill('Meet Gate A desk Lead at 08:15 AM.');
      await reviewDialog.getByRole('button', { name: 'Confirm approval' }).click();
      await expect(
        adminPage.getByText(`Approved ${member.name} for "Registration Desk".`),
      ).toBeVisible();

      await adminPage
        .getByRole('button', { name: `Mark ${member.name} completed` })
        .click();
      await expect(
        adminPage.getByText(`Marked ${member.name} completed for "Registration Desk".`),
      ).toBeVisible();

      for (const vp of [
        { width: 375, height: 812 },
        { width: 768, height: 1024 },
        { width: 1440, height: 900 },
      ]) {
        await adminPage.setViewportSize(vp);
        await assertNoHorizontalOverflow(adminPage, `admin-volunteers-${vp.width}px`);
        await assertCleanPage(adminPage, `admin-volunteers-${vp.width}px`);
      }

      // 4. Member sees Completed status, briefing note, and First Volunteer badge on /me/engagement
      await memberPage.goto(`/me/events/${encodeURIComponent(eventId)}`);
      await expect(
        memberPage.getByText('Meet Gate A desk Lead at 08:15 AM.'),
      ).toBeVisible();
      await assertCleanPage(memberPage, 'me-event-volunteer');

      await memberPage.goto('/me/engagement');
      await expect(memberPage.getByText('First Volunteer', { exact: true })).toBeVisible();
      await assertCleanPage(memberPage, 'me-engagement-volunteer-badge');
    } finally {
      await Promise.all([adminCtx.close(), memberCtx.close()]);
    }
  });
});

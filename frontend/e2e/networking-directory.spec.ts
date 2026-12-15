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

test.describe('Phase 2 Attendee Networking Directory (consent, search, PII isolation, mobile & CSP)', () => {
  test('profile tags, per-event opt-in, search/tag filters, outsider block, instant withdrawal, zero CSP errors', async ({
    browser,
    request,
  }) => {
    test.setTimeout(90_000);

    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const eventTitle = `FCAJ Networking Directory E2E ${Date.now()}`;
    const eventId = await apiCreateAndPublishEvent(request, adminAuth, {
      title: eventTitle,
      capacity: 10,
    });

    const alice = await apiRegisterAndVerify(request, {
      email: uniqueEmail('e2e-dir-alice'),
      name: 'Nguyễn Phương Thảo',
    });
    const aliceAuth = await apiLogin(request, alice.email, alice.password);
    await apiApplyAndApproveMember(request, adminAuth, aliceAuth, eventId);

    const bob = await apiRegisterAndVerify(request, {
      email: uniqueEmail('e2e-dir-bob'),
      name: 'Trần Anh Khoa',
    });
    const bobAuth = await apiLogin(request, bob.email, bob.password);
    await apiApplyAndApproveMember(request, adminAuth, bobAuth, eventId);

    const outsider = await apiRegisterAndVerify(request, {
      email: uniqueEmail('e2e-dir-out'),
      name: 'Outsider User',
    });

    const aliceCtx = await browser.newContext();
    const bobCtx = await browser.newContext({ viewport: { width: 375, height: 812 } });
    const outsiderCtx = await browser.newContext();

    const alicePage = await aliceCtx.newPage();
    const bobPage = await bobCtx.newPage();
    const outsiderPage = await outsiderCtx.newPage();

    await attachCspAndErrorGuards(alicePage);
    await attachCspAndErrorGuards(bobPage);
    await attachCspAndErrorGuards(outsiderPage);

    try {
      // 1. Alice saves technical interests on her profile settings page.
      await loginViaUi(alicePage, alice.email, alice.password);
      await alicePage.goto('/me/profile#technical-interests');
      const interestsSection = alicePage.locator('#technical-interests');
      await interestsSection.getByRole('button', { name: '+ AWS Serverless' }).click();
      await interestsSection.getByRole('button', { name: 'Save technical interests' }).click();
      await expect(alicePage.getByText('Technical interests updated.')).toBeVisible();

      // 2. Alice opens Event Participation page, sees directory card, opens modal, and opts in cleanly.
      await alicePage.goto(`/me/events/${eventId}`);
      await expect(alicePage.getByText('Not listed')).toBeVisible();
      await alicePage.getByRole('button', { name: 'Manage visibility' }).click();

      const modal = alicePage.getByRole('dialog', { name: 'Attendee directory visibility' });
      await expect(modal).toBeVisible();
      await modal.getByLabel(/Show my LinkedIn link/i).uncheck();
      await modal.getByLabel(/List my profile in this event/i).check();
      await modal.getByRole('button', { name: '+ Containers & EKS' }).click();
      await modal
        .getByLabel(/Short networking note/i)
        .fill('Building Serverless APIs in Da Nang');
      await modal.getByRole('button', { name: 'Save directory settings' }).click();
      await expect(modal).not.toBeVisible();
      await expect(alicePage.getByText('Visible in directory')).toBeVisible();

      // 3. Bob browses the mobile-viewport directory, filters & searches diacritics, and sees zero PII leaks.
      await loginViaUi(bobPage, bob.email, bob.password);
      await bobPage.goto(`/events/${eventId}`);
      await bobPage.getByRole('link', { name: 'Open networking directory' }).click();
      await expect(bobPage).toHaveURL(new RegExp(`/events/${eventId}/directory$`));

      await expect(bobPage.getByText('Nguyễn Phương Thảo')).toBeVisible();
      await expect(bobPage.getByText('Building Serverless APIs in Da Nang')).toBeVisible();
      const bodyText = await bobPage.locator('main').innerText();
      expect(bodyText).not.toContain(alice.email);
      expect(bodyText).not.toContain('facebook.com');
      expect(bodyText).not.toContain('e2e-applicant'); // Masked LinkedIn URL must stay hidden.

      await bobPage.getByLabel('Search members').fill('phuong thao');
      await expect(bobPage.getByText('Nguyễn Phương Thảo')).toBeVisible();
      await bobPage.getByRole('button', { name: '#Containers & EKS (1)' }).click();
      await expect(bobPage.getByText('Nguyễn Phương Thảo')).toBeVisible();

      await assertNoHorizontalOverflow(bobPage, 'directory-mobile');
      await assertCleanPage(bobPage, 'directory-bob');

      // 4. Outsider visiting directory URL directly sees non-participant access notice.
      await loginViaUi(outsiderPage, outsider.email, outsider.password);
      await outsiderPage.goto(`/events/${eventId}/directory`);
      await expect(
        outsiderPage.getByText(/Only confirmed attendees, approved speakers, and event organizers/i),
      ).toBeVisible();
      await assertCleanPage(outsiderPage, 'directory-outsider');

      // 5. Alice withdraws consent immediately; Bob reload sees 0 listed members.
      await alicePage.goto(`/events/${eventId}/directory`);
      await alicePage.getByRole('button', { name: 'Leave directory' }).click();
      await alicePage
        .getByRole('dialog', { name: 'Leave the Attendee Networking Directory?' })
        .getByRole('button', { name: 'Remove my card' })
        .click();
      await expect(
        alicePage.getByText('Your card was removed from this event’s directory immediately.'),
      ).toBeVisible();
      await assertCleanPage(alicePage, 'directory-alice');

      await bobPage.reload();
      await expect(
        bobPage.getByText(/No (directory members match these filters|members listed yet)/i),
      ).toBeVisible();
    } finally {
      await aliceCtx.close();
      await bobCtx.close();
      await outsiderCtx.close();
    }
  });
});

import { expect, test } from '@playwright/test';
import {
  BASE_URL,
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

test.describe('Live Polls & Mini-Quizzes E2E', () => {
  test('organizer lifecycle, attendee voting, conditional 304 polling, CSP, responsive, and zero-PII presenter mode', async ({
    browser,
    request,
  }) => {
    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const eventTitle = `Live Polls E2E ${Date.now().toString(36)}`;
    const eventId = await apiCreateAndPublishEvent(request, adminAuth, {
      title: eventTitle,
      capacity: 20,
    });

    const attendeeCreds = await apiRegisterAndVerify(request, {
      email: uniqueEmail('polls-e2e'),
      name: 'Minh Voter',
    });
    const attendeeAuth = await apiLogin(request, attendeeCreds.email, attendeeCreds.password);
    await apiApplyAndApproveMember(request, adminAuth, attendeeAuth, eventId);

    const adminContext = await browser.newContext();
    const attendeeContext = await browser.newContext();
    const adminPage = await adminContext.newPage();
    const attendeePage = await attendeeContext.newPage();
    await attachCspAndErrorGuards(adminPage);
    await attachCspAndErrorGuards(attendeePage);

    try {
      // 1. Admin creates and opens an identified mini-quiz inside Live Ops tab.
      await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
      await adminPage.goto(`/admin/events/${eventId}?tab=live`);
      await expect(adminPage.getByRole('heading', { name: /Live polls & mini-quizzes/i })).toBeVisible();

      await adminPage.getByRole('button', { name: 'Create poll' }).click();
      const pollDialog = adminPage.getByRole('dialog');
      await pollDialog.getByLabel(/^Question/i).fill('Which HTTP status signals unchanged poll ETag?');
      await pollDialog.getByLabel(/Interaction type/i).selectOption('quiz');
      await pollDialog.getByRole('textbox', { name: 'Option 1' }).fill('304 Not Modified');
      await pollDialog.getByRole('textbox', { name: 'Option 2' }).fill('418 I am a teapot');
      await pollDialog.getByRole('checkbox', { name: /Mark option 1 as correct/i }).click();
      await pollDialog.getByLabel(/Post-reveal answer explanation/i).fill('304 avoids resending identical JSON.');
      await pollDialog.getByRole('button', { name: 'Create draft' }).click();

      await expect(
        adminPage.getByText('Which HTTP status signals unchanged poll ETag?'),
      ).toBeVisible();
      await adminPage.getByRole('button', { name: 'Open poll' }).click();
      await assertCleanPage(adminPage, `/admin/events/${eventId}?tab=live`);

      // 2. Attendee loads /events/:eventId across viewports, sees answer withheld pre-reveal, and votes.
      await loginViaUi(attendeePage, attendeeCreds.email, attendeeCreds.password);
      await attendeePage.goto(`${BASE_URL}/events/${eventId}`);

      await expect(
        attendeePage.getByRole('heading', {
          name: 'Which HTTP status signals unchanged poll ETag?',
        }),
      ).toBeVisible();
      await expect(attendeePage.getByText('304 avoids resending identical JSON.')).toHaveCount(0);
      await expect(attendeePage.getByText('Correct answer')).toHaveCount(0);

      await attendeePage.getByRole('radio', { name: '304 Not Modified' }).check();
      await attendeePage.getByRole('button', { name: 'Submit vote' }).click();
      await expect(attendeePage.getByText('Your pick')).toBeVisible();
      await assertCleanPage(attendeePage, `/events/${eventId}`);

      for (const viewport of [
        { width: 375, height: 812 },
        { width: 768, height: 1024 },
        { width: 1440, height: 900 },
      ]) {
        await attendeePage.setViewportSize(viewport);
        await assertNoHorizontalOverflow(attendeePage, `/events/${eventId} (${viewport.width}px)`);
      }

      // Verify conditional revalidation emits 304 Not Modified cleanly on steady state.
      // Steady-state timer polling pauses while SSE is live, so revalidate explicitly.
      let got304 = false;
      for (let attempt = 0; attempt < 3 && !got304; attempt += 1) {
        const pollGetPromise = attendeePage.waitForResponse(
          (res) =>
            res.url().includes(`/api/v1/events/${eventId}/polls`) &&
            res.request().method() === 'GET',
          { timeout: 10_000 },
        );
        await attendeePage.getByRole('button', { name: 'Refresh' }).click();
        const pollRes = await pollGetPromise;
        if (pollRes.status() === 304) {
          got304 = true;
        }
      }
      expect(got304).toBe(true);

      // 3. Organizer opens full-screen presenter route, verifies zero sidebar + zero voter PII + reveal flow.
      await adminPage.goto(`/admin/events/${eventId}/live-polls/present`);
      await expect(adminPage.getByText('Live Polls Stage')).toBeVisible();
      await expect(adminPage.locator('nav[aria-label="Admin navigation"]')).toHaveCount(0);

      const destination = adminPage.getByRole('group', { name: 'QR destination' });
      const pollQr = destination.getByRole('button', { name: 'Poll' });
      const feedbackQr = destination.getByRole('button', { name: 'Feedback' });
      await expect(pollQr).toHaveAttribute('aria-pressed', 'true');
      await feedbackQr.click();
      await expect(feedbackQr).toHaveAttribute('aria-pressed', 'true');
      await expect(adminPage.getByRole('img', { name: 'Event feedback QR code' })).toBeVisible();
      await expect(adminPage.getByText(`/events/${eventId}#feedback`, { exact: true })).toBeVisible();
      await pollQr.click();
      await expect(adminPage.getByRole('img', { name: 'Live poll QR code' })).toBeVisible();

      const stageText = await adminPage.locator('main').innerText();
      expect(stageText).not.toContain(attendeeCreds.email);
      expect(stageText).not.toContain('Minh Voter');

      await adminPage.getByRole('button', { name: /Reveal answer/i }).click();
      await expect(adminPage.getByText('Answer revealed', { exact: true })).toBeVisible();
      await expect(adminPage.getByText('304 avoids resending identical JSON.')).toBeVisible();
      await assertCleanPage(adminPage, `/admin/events/${eventId}/live-polls/present`);
      await assertNoHorizontalOverflow(adminPage, `/admin/events/${eventId}/live-polls/present`);

      // 4. Attendee sees revealed explanation & accuracy state on next poll tick.
      await expect(attendeePage.getByText('You picked the exact correct quiz answer!')).toBeVisible({
        timeout: 15_000,
      });
    } finally {
      await adminContext.close();
      await attendeeContext.close();
    }
  });
});

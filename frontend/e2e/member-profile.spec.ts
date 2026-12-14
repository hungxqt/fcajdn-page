import { expect, test } from '@playwright/test';
import {
  apiLogin,
  apiRegisterAndVerify,
  assertCleanPage,
  assertNoHorizontalOverflow,
  attachCspAndErrorGuards,
  BASE_URL,
  loginViaUi,
  uniqueEmail,
} from './helpers';

test.describe('Community membership profile (P4-F01)', () => {
  test('enforces strict opt-in 404 by default, supports owner preview, publishes with section toggles, and hides cleanly when disabled', async ({
    page,
    browser,
    request,
  }) => {
    await attachCspAndErrorGuards(page);

    const member = await apiRegisterAndVerify(request, {
      email: uniqueEmail('member-e2e'),
      name: 'Da Nang Cloud Member',
    });
    const session = await apiLogin(request, member.email, member.password);
    const memberUrl = `${BASE_URL}/members/${session.userId}`;

    // 1. Visitor cannot view opted-out profile (404 + clean empty state, zero CSP issues).
    await page.goto(memberUrl, { waitUntil: 'networkidle' });
    await expect(page.getByText('Member profile not found')).toBeVisible();
    await assertCleanPage(page, 'private member 404 view');
    await assertNoHorizontalOverflow(page, 'private member 404 view');

    // 2. Owner signs in and checks preview + Account settings section.
    await loginViaUi(page, member.email, member.password);
    await page.goto(`${BASE_URL}/me/account/profile#member-profile`, { waitUntil: 'networkidle' });

    const section = page.locator('#member-profile');
    await expect(section.getByRole('heading', { name: 'Community membership profile' })).toBeVisible();

    await section.getByRole('link', { name: /Preview profile/i }).click();
    await expect(page).toHaveURL(new RegExp(`/members/${session.userId}$`));
    await expect(page.getByText('Owner preview mode')).toBeVisible();
    await expect(page.getByRole('heading', { name: 'Da Nang Cloud Member' })).toBeVisible();
    await assertCleanPage(page, 'owner preview member profile');
    await assertNoHorizontalOverflow(page, 'owner preview member profile');

    // 3. Configure bio, interest tag, toggle links off, enable public profile, and save.
    await page.getByRole('link', { name: /Configure visibility/i }).click();
    await expect(section.getByRole('switch', { name: /Make my community profile public/i })).toBeVisible();

    await section.getByLabel(/Member bio/i).fill('Building AWS serverless architectures in Central Vietnam.');
    await section.getByLabel(/Community interests/i).fill('aws-lambda');
    await section.getByLabel(/Community interests/i).press('Enter');

    await section.getByRole('switch', { name: /Make my community profile public/i }).click();
    await section.getByRole('switch', { name: /Public developer links/i }).click();
    await section.getByRole('button', { name: /Save community profile/i }).click();
    await expect(section.getByText(/Community profile settings saved and published/i)).toBeVisible();
    await assertCleanPage(page, 'member profile settings save');

    // 4. Separate unauthenticated browser context can view public profile without PII or hidden links.
    const guestCtx = await browser.newContext();
    const guestPage = await guestCtx.newPage();
    await attachCspAndErrorGuards(guestPage);
    await guestPage.goto(memberUrl, { waitUntil: 'networkidle' });
    await expect(guestPage.getByRole('heading', { name: 'Da Nang Cloud Member' })).toBeVisible();
    await expect(
      guestPage.getByText('Building AWS serverless architectures in Central Vietnam.'),
    ).toBeVisible();
    await expect(guestPage.getByText('aws-lambda')).toBeVisible();
    await expect(guestPage.getByText('Owner preview mode')).toHaveCount(0);
    await expect(guestPage.getByRole('link', { name: 'LinkedIn' })).toHaveCount(0);
    await assertCleanPage(guestPage, 'public member profile');
    await assertNoHorizontalOverflow(guestPage, 'public member profile');

    // Responsive mobile viewport check cleanly fits without overflow.
    await guestPage.setViewportSize({ width: 375, height: 812 });
    await assertNoHorizontalOverflow(guestPage, 'public member profile mobile');

    // 5. Re-toggling `public_profile_enabled` to false hides public profile immediately.
    await section.getByRole('switch', { name: /Make my community profile public/i }).click();
    await section.getByRole('button', { name: /Save community profile/i }).click();
    await expect(section.getByText(/profile remains private/i)).toBeVisible();

    await guestPage.reload({ waitUntil: 'networkidle' });
    await expect(guestPage.getByText('Member profile not found')).toBeVisible();
    await assertCleanPage(guestPage, 're-hidden member profile');

    await guestCtx.close();
  });
});

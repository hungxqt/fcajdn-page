import { expect, test } from '@playwright/test';
import {
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  apiLogin,
  apiRegisterAndVerify,
  assertCleanPage,
  attachCspAndErrorGuards,
  loginViaUi,
  uniqueEmail,
} from './helpers';

test.describe('P4-F03 Topic Bank End-to-End Workflows', () => {
  test('member suggest, similar search, speaker interest, withdraw, and admin moderation + merge pass under strict CSP', async ({
    browser,
    request,
  }) => {
    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const author = await apiRegisterAndVerify(request, {
      email: uniqueEmail('e2e-topic-author'),
      name: 'E2E Topic Author',
      subscribe: false,
    });
    const speaker = await apiRegisterAndVerify(request, {
      email: uniqueEmail('e2e-topic-speaker'),
      name: 'E2E Topic Speaker',
      subscribe: false,
    });

    const suffix = Date.now();
    const canonicalTitle = `Zero-Downtime Aurora Upgrades ${suffix}`;
    const dupTitle = `Zero-Downtime Aurora Postgres Upgrades ${suffix}`;
    const withdrawTitle = `Withdrawable Draft Idea ${suffix}`;

    // 1. Author suggests canonical topic + withdrawable topic on UI.
    const authorCtx = await browser.newContext();
    const authorPage = await authorCtx.newPage();
    await attachCspAndErrorGuards(authorPage);
    await loginViaUi(authorPage, author.email, author.password);

    await authorPage.goto('/topic-bank');
    await expect(authorPage.getByRole('heading', { name: 'Community topic bank' })).toBeVisible();

    await authorPage.getByRole('button', { name: 'Suggest a topic' }).click();
    await authorPage.getByLabel(/Topic title/).fill(canonicalTitle);
    await authorPage.getByRole('button', { name: 'Post topic request' }).click();
    await expect(authorPage.getByRole('link', { name: canonicalTitle })).toBeVisible();

    // Verify similar-topic check highlights canonicalTitle while creating another topic.
    await authorPage.getByRole('button', { name: 'Suggest a topic' }).click();
    await authorPage.getByLabel(/Topic title/).fill(`Zero-Downtime Aurora ${suffix}`);
    await expect(
      authorPage.getByRole('region', { name: 'Similar topics already requested' }),
    ).toBeVisible({ timeout: 5_000 });
    await authorPage.getByLabel(/Topic title/).fill(dupTitle);
    await authorPage.getByRole('button', { name: 'Post topic request' }).click();
    await expect(authorPage.getByRole('link', { name: dupTitle })).toBeVisible();

    // Suggest a third topic and withdraw it from UI.
    await authorPage.getByRole('button', { name: 'Suggest a topic' }).click();
    await authorPage.getByLabel(/Topic title/).fill(withdrawTitle);
    await authorPage.getByRole('button', { name: 'Post topic request' }).click();
    await expect(authorPage.getByRole('link', { name: withdrawTitle })).toBeVisible();

    await authorPage.getByRole('link', { name: withdrawTitle }).click();
    await authorPage.waitForURL(/\/topic-bank\/.+/);
    await expect(authorPage.getByRole('link', { name: 'View all topics' })).toBeVisible();
    await authorPage.getByRole('button', { name: 'Withdraw' }).click();
    await authorPage.getByRole('button', { name: 'Withdraw topic' }).click();
    await expect(authorPage.getByText('Topic request withdrawn.')).toBeVisible();
    await assertCleanPage(authorPage, '/topic-bank/:id');
    await authorCtx.close();

    // 2. Speaker signals willingness to speak on canonical topic.
    const speakerCtx = await browser.newContext();
    const speakerPage = await speakerCtx.newPage();
    await attachCspAndErrorGuards(speakerPage);
    await loginViaUi(speakerPage, speaker.email, speaker.password);
    await speakerPage.goto('/topic-bank');
    const canonicalHeading = speakerPage.getByRole('link', { name: canonicalTitle });
    await expect(canonicalHeading).toBeVisible();
    await canonicalHeading.click();
    await speakerPage.waitForURL(/\/topic-bank\/.+/);
    const canonicalUrl = speakerPage.url();
    await expect(speakerPage.getByRole('link', { name: 'View all topics' })).toBeVisible();
    await speakerPage.getByRole('button', { name: 'I can speak on this' }).click();
    await speakerPage.getByLabel(/Optional pitch note/).fill('I run Aurora blue/green cutovers.');
    await speakerPage.getByRole('button', { name: 'Save speaker interest' }).click();
    await expect(speakerPage.getByRole('button', { name: 'Speaking interest saved' })).toBeVisible();
    await assertCleanPage(speakerPage, '/topic-bank/:id speaker interest');
    await speakerCtx.close();

    // 3. Admin moderates note, inspects interested speakers, and merges duplicate.
    const adminCtx = await browser.newContext();
    const adminPage = await adminCtx.newPage();
    await attachCspAndErrorGuards(adminPage);
    await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);

    await adminPage.goto('/admin/topic-bank');
    const dupRow = adminPage.locator('tr', { hasText: dupTitle });
    await expect(dupRow).toBeVisible();
    await dupRow.getByRole('button', { name: 'Merge' }).click();
    const targetSelect = adminPage.getByLabel(/Canonical target topic/);
    const canonicalValue = await targetSelect
      .locator('option', { hasText: canonicalTitle })
      .getAttribute('value');
    expect(canonicalValue).toBeTruthy();
    await targetSelect.selectOption(canonicalValue!);
    await adminPage.getByRole('button', { name: 'Merge duplicate' }).click();
    await expect(adminPage.getByText(/Merged "/)).toBeVisible();

    const canonicalRow = adminPage.locator('tr', { hasText: canonicalTitle });
    await canonicalRow.getByRole('button', { name: /Speakers \(1\)/ }).click();
    await expect(adminPage.getByText(speaker.name)).toBeVisible();
    await expect(adminPage.getByText('I run Aurora blue/green cutovers.')).toBeVisible();
    await adminPage.getByRole('button', { name: 'Close', exact: true }).click();
    await assertCleanPage(adminPage, '/admin/topic-bank');
    await adminCtx.close();

    // Verify canonical page stays clean under anonymous access too.
    const anonCtx = await browser.newContext();
    const anonPage = await anonCtx.newPage();
    await attachCspAndErrorGuards(anonPage);
    await anonPage.goto(canonicalUrl);
    await expect(anonPage.getByRole('heading', { name: canonicalTitle })).toBeVisible();
    await assertCleanPage(anonPage, '/topic-bank/:id anonymous');
    await anonCtx.close();
    void adminAuth;
  });
});

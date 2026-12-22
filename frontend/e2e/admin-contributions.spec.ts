import { expect, test, type Page } from '@playwright/test';
import {
  apiAdminSession,
  createCompletedEventWithStaff,
  createMember,
} from './contributions-helpers';
import {
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  assertCleanPage,
  attachCspAndErrorGuards,
  loginViaUi,
} from './helpers';

/**
 * Admin contribution tools (ADR-056, design 4.7 and 4.13): a capability holder records an
 * adjustment through step-up, runs a bulk award with its preview, and reverses a row, which the
 * owner sees struck through and the public doesn't see.
 */

async function confirmStepUp(page: Page): Promise<void> {
  const dialog = page.getByRole('dialog', { name: 'Verify your identity' });
  await expect(dialog).toBeVisible();
  await dialog.getByLabel('Current password').fill(E2E_ADMIN_PASSWORD);
  await dialog.getByRole('button', { name: 'Confirm password' }).click();
  await expect(dialog).toHaveCount(0);
}

test.describe('Admin contribution tools', () => {
  test('adjustment through step-up, bulk award with preview, and a reversal', async ({ page, browser, request }) => {
    test.setTimeout(120_000);
    await attachCspAndErrorGuards(page);
    const admin = await apiAdminSession(request);
    const stamp = Date.now().toString(36);
    const member = await createMember(request, `Ledger Member ${stamp}`);
    const eventTitle = `Contribution E2E Event ${stamp}`;
    const eventId = await createCompletedEventWithStaff(request, admin, eventTitle, [member.id]);

    await loginViaUi(page, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    await page.goto('/admin/contributions');
    await expect(page.getByRole('tablist', { name: 'Contribution tools' })).toBeVisible();

    // 1. Find the member and record an adjustment; the first save asks for step-up.
    await page.getByLabel('Find a member').fill(member.email);
    await page.getByRole('button', { name: 'Search' }).click();
    await page.getByRole('button', { name: member.name }).click();
    await expect(page.getByRole('heading', { level: 2, name: member.name })).toBeVisible();
    await page.getByRole('button', { name: 'Record contribution' }).click();
    const entryDialog = page.getByRole('dialog', { name: `Record contribution for ${member.name}` });
    await entryDialog.getByLabel('Entry type').selectOption('adjustment');
    await entryDialog.getByLabel('Points').fill('15');
    await entryDialog.getByLabel('Public description').fill('E2E adjustment for the welcome desk');
    await entryDialog.getByLabel('Internal reason').fill('Playwright e2e adjustment');
    await entryDialog.getByRole('button', { name: 'Save entry' }).click();
    await confirmStepUp(page);
    await expect(page.getByText('Entry saved. New all-time total: 15.')).toBeVisible();

    // 2. Bulk award organizer duty for the completed event, after its preview.
    await page.getByRole('tab', { name: 'Operations' }).click();
    await page.getByRole('button', { name: 'Bulk award for an event' }).click();
    const bulk = page.getByRole('dialog', { name: 'Bulk award for an event' });
    await bulk.getByLabel('Event ID').fill(eventId);
    await bulk.getByRole('button', { name: 'Load people' }).click();
    await bulk.getByRole('checkbox', { name: new RegExp(member.name) }).check();
    await bulk.getByRole('button', { name: 'Preview', exact: true }).click();
    await expect(bulk.getByRole('heading', { name: /^Preview: 1 awards/ })).toBeVisible();
    await expect(bulk.getByRole('cell', { name: new RegExp(member.name) })).toBeVisible();
    await bulk.getByLabel('Internal reason').fill('Playwright e2e bulk award');
    await bulk.getByRole('button', { name: 'Confirm awards' }).click();
    await confirmStepUp(page);
    await expect(bulk).toHaveCount(0);

    // 3. Reverse the adjustment from the member's ledger (the tab keeps the open member).
    await page.getByRole('tab', { name: 'Members' }).click();
    await expect(page.getByRole('heading', { level: 2, name: member.name })).toBeVisible();
    const ledger = page.locator('section[aria-labelledby="contribution-ledger-heading"]');
    const adjustmentRow = ledger.getByRole('row').filter({ hasText: 'E2E adjustment for the welcome desk' });
    await expect(ledger.getByRole('row').filter({ hasText: eventTitle })).toHaveCount(1);
    await adjustmentRow.getByRole('button', { name: 'Reverse' }).click();
    const reverse = page.getByRole('dialog', { name: 'Reverse entry' });
    await reverse.getByLabel('Internal reason').fill('Playwright e2e reversal');
    await reverse.getByRole('button', { name: 'Reverse entry' }).click();
    await confirmStepUp(page);
    await expect(page.getByText(/^Entry reversed\./)).toBeVisible();
    await assertCleanPage(page, 'admin contributions');

    // 4. The owner sees the reversed row struck through; the public doesn't see it.
    const ownerContext = await browser.newContext();
    const guestContext = await browser.newContext();
    try {
      const owner = await ownerContext.newPage();
      await attachCspAndErrorGuards(owner);
      await loginViaUi(owner, member.email, member.password);
      await owner.goto(`/members/${member.id}/contributions`);
      const ownerHistory = owner.locator('[data-slot="contribution-history"]');
      const reversedRow = ownerHistory.locator('li[data-status="reversed"]').filter({ hasText: 'E2E adjustment for the welcome desk' });
      await expect(reversedRow).toBeVisible();
      await expect(reversedRow.locator('del')).toBeVisible();
      await expect(reversedRow).toContainText('Reversed on');
      await expect(ownerHistory).toContainText(eventTitle);
      await assertCleanPage(owner, 'owner contribution history');

      const guest = await guestContext.newPage();
      await attachCspAndErrorGuards(guest);
      await guest.goto(`/members/${member.id}/contributions`);
      const guestHistory = guest.locator('[data-slot="contribution-history"]');
      await expect(guestHistory).toContainText(eventTitle);
      await expect(guestHistory).not.toContainText('E2E adjustment for the welcome desk');
      await assertCleanPage(guest, 'public contribution history');
    } finally {
      await ownerContext.close();
      await guestContext.close();
    }
  });
});

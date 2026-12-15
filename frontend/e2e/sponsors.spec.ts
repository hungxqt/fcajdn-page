import { expect, test, type Page } from '@playwright/test';
import { PNG } from 'pngjs';
import {
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  apiCreateAndPublishEvent,
  apiLogin,
  assertCleanPage,
  assertNoHorizontalOverflow,
  attachCspAndErrorGuards,
  loginViaUi,
} from './helpers';

function buildAlphaPng(width: number, height: number): Buffer {
  const png = new PNG({ width, height });
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const idx = (width * y + x) << 2;
      png.data[idx] = 20;
      png.data[idx + 1] = 110;
      png.data[idx + 2] = 200;
      png.data[idx + 3] = x < width / 2 ? 0 : 255;
    }
  }
  return PNG.sync.write(png);
}

async function mountCompletedStatus(page: Page, eventId: string): Promise<void> {
  await page.route(`**/api/v1/events/${encodeURIComponent(eventId)}`, async (route) => {
    if (route.request().method() !== 'GET') {
      await route.continue();
      return;
    }
    const resp = await route.fetch();
    const json = (await resp.json()) as Record<string, unknown>;
    json.status = 'completed';
    await route.fulfill({ response: resp, body: JSON.stringify(json) });
  });
}

test.describe('Phase 3 Sponsors & Partners Management (catalog, logo upload, event tiers, CSP & viewports)', () => {
  test('catalog CRUD, alpha WebP logo upload, event attach & keyboard reorder, homepage partners, recap band, clone opt-in, and zero CSP violations', async ({
    browser,
    request,
  }) => {
    test.setTimeout(90_000);

    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const suffix = Date.now();
    const eventTitle = `FCAJ Sponsors E2E ${suffix}`;
    const eventId = await apiCreateAndPublishEvent(request, adminAuth, {
      title: eventTitle,
      capacity: 25,
    });

    const primaryName = `Acme Cloud ${suffix}`;
    const secondaryName = `Beta DevHub ${suffix}`;

    const adminCtx = await browser.newContext();
    const publicCtx = await browser.newContext();
    const adminPage = await adminCtx.newPage();
    const publicPage = await publicCtx.newPage();

    await Promise.all([
      attachCspAndErrorGuards(adminPage),
      attachCspAndErrorGuards(publicPage),
    ]);

    try {
      // 1. Admin opens /admin/sponsors, creates 2 sponsors (one featured community partner), uploads transparent PNG logo.
      await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
      await adminPage.goto('/admin/sponsors');
      await expect(adminPage.getByRole('heading', { name: 'Sponsors & Partners' })).toBeVisible();

      // Create primary sponsor (featured Community Partner)
      await adminPage.getByRole('button', { name: 'Add sponsor' }).click();
      const createDialog = adminPage.locator('dialog[open]').first();
      await createDialog.getByLabel(/Sponsor or partner name/i).fill(primaryName);
      await createDialog.getByLabel(/Short summary/i).fill('Cloud partner for hands-on workshops.');
      await createDialog.getByLabel(/Website URL/i).fill('https://acme.example.com');
      await createDialog.getByLabel(/Promo CTA label/i).fill('Claim cloud credits');
      await createDialog.getByLabel(/Promo CTA URL/i).fill('https://acme.example.com/credits');
      await createDialog.getByLabel(/Feature as Community Partner on homepage/i).click();
      await createDialog.getByRole('button', { name: 'Create sponsor' }).click();
      await expect(adminPage.getByText(`Added sponsor "${primaryName}"`)).toBeVisible();

      // Upload transparent RGBA PNG logo on primary sponsor
      await adminPage
        .locator('li', { hasText: primaryName })
        .getByRole('button', { name: /Upload logo/i })
        .click();
      const logoDialog = adminPage.locator('dialog[open]').first();
      await logoDialog.locator('input[type="file"]').setInputFiles({
        name: 'acme-alpha.png',
        mimeType: 'image/png',
        buffer: buildAlphaPng(180, 90),
      });
      await logoDialog.getByRole('button', { name: 'Upload logo' }).click();
      await expect(adminPage.getByText(`Uploaded logo for "${primaryName}"`)).toBeVisible({
        timeout: 15_000,
      });
      await logoDialog.getByRole('button', { name: 'Close', exact: true }).click();

      // Create secondary sponsor
      await adminPage.getByRole('button', { name: 'Add sponsor' }).click();
      const secondDialog = adminPage.locator('dialog[open]').first();
      await secondDialog.getByLabel(/Sponsor or partner name/i).fill(secondaryName);
      await secondDialog.getByLabel(/Website URL/i).fill('https://betadevhub.example.com');
      await secondDialog.getByRole('button', { name: 'Create sponsor' }).click();
      await expect(adminPage.getByText(`Added sponsor "${secondaryName}"`)).toBeVisible();

      await assertCleanPage(adminPage, 'admin-sponsors-catalog');

      // 2. Attach both sponsors to the event in Gold tier and reorder with keyboard.
      await adminPage.goto(`/admin/events/${encodeURIComponent(eventId)}?tab=sponsors`);
      await expect(adminPage.getByRole('heading', { name: /Event Sponsors/i })).toBeVisible();

      for (const name of [primaryName, secondaryName]) {
        await adminPage.getByRole('button', { name: 'Attach sponsor' }).click();
        const attachDialog = adminPage.locator('dialog[open]').first();
        await attachDialog.getByRole('combobox', { name: /Catalog sponsor/i }).selectOption({ label: name });
        await attachDialog.getByLabel(/Sponsorship tier/i).selectOption('gold');
        await attachDialog.getByRole('button', { name: 'Attach sponsor' }).last().click();
        await expect(adminPage.getByText(`Attached "${name}"`)).toBeVisible();
      }

      const moveUpSecondary = adminPage.getByRole('button', {
        name: `Move ${secondaryName} up`,
      });
      await moveUpSecondary.focus();
      await moveUpSecondary.press('Enter');
      await expect(
        adminPage.locator('[role="status"]', { hasText: `Moved ${secondaryName} up` }),
      ).toHaveCount(1);

      // Check CloneEventModal defaults unchecked, and opt-in checkbox works cleanly
      await adminPage.getByRole('button', { name: /Duplicate event/i }).click();
      const cloneDialog = adminPage.getByRole('dialog', { name: /Duplicate event/i });
      const copySponsors = cloneDialog.getByLabel(/Copy event sponsors/i);
      await expect(copySponsors).not.toBeChecked();
      await copySponsors.check();
      await expect(copySponsors).toBeChecked();
      await cloneDialog.getByRole('button', { name: 'Cancel' }).click();

      // 3. Public EventDetailPage & recap band & HomePage Community Partners across 375px / 768px / 1440px.
      await publicPage.goto(`/events/${encodeURIComponent(eventId)}`);
      await expect(publicPage.getByRole('heading', { name: 'Sponsors & Partners' })).toBeVisible();
      await expect(publicPage.getByRole('img', { name: `${primaryName} logo` })).toBeVisible();
      await expect(publicPage.getByRole('link', { name: /Claim cloud credits/i })).toBeVisible();

      for (const vp of [
        { width: 375, height: 812 },
        { width: 768, height: 1024 },
        { width: 1440, height: 900 },
      ]) {
        await publicPage.setViewportSize(vp);
        await assertNoHorizontalOverflow(publicPage, `event-sponsors-${vp.width}px`);
        await assertCleanPage(publicPage, `event-sponsors-${vp.width}px`);
      }

      // Recap "Supported by" band on completed event view
      await mountCompletedStatus(publicPage, eventId);
      await publicPage.reload();
      await expect(publicPage.getByRole('heading', { name: 'Supported by' })).toBeVisible();
      await assertCleanPage(publicPage, 'event-sponsors-recap');

      // HomePage Community Partners section
      await publicPage.goto('/');
      await expect(publicPage.getByRole('heading', { name: 'Community Partners' })).toBeVisible();
      await expect(publicPage.getByText(primaryName)).toBeVisible();
      await publicPage.setViewportSize({ width: 375, height: 812 });
      await assertNoHorizontalOverflow(publicPage, 'home-community-partners-375px');
      await assertCleanPage(publicPage, 'home-community-partners');
    } finally {
      await Promise.all([adminCtx.close(), publicCtx.close()]);
    }
  });
});

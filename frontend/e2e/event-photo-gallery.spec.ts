import { expect, test, type Page } from '@playwright/test';
import { PNG } from 'pngjs';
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

function buildValidPngBuffer(width: number, height: number, seedR: number, seedG: number): Buffer {
  const png = new PNG({ width, height });
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const idx = (width * y + x) << 2;
      png.data[idx] = (x * 3 + seedR) % 256;
      png.data[idx + 1] = (y * 5 + seedG) % 256;
      png.data[idx + 2] = 140;
      png.data[idx + 3] = 255;
    }
  }
  return PNG.sync.write(png);
}

/**
 * AfterThisEventSection mounts on completed events; when running against freshly published E2E
 * fixtures before `complete_past_events` runs, flip only the event detail GET payload `status` to
 * `'completed'` while keeping all `/photos*` API calls live against the server.
 */
async function mountCompletedStatusForGallery(page: Page, eventId: string): Promise<void> {
  await page.route(`**/api/v1/events/${encodeURIComponent(eventId)}`, async (route) => {
    if (route.request().method() !== 'GET') {
      await route.continue();
      return;
    }
    const resp = await route.fetch();
    const json = (await resp.json()) as Record<string, unknown>;
    json.status = 'completed';
    await route.fulfill({
      response: resp,
      body: JSON.stringify(json),
    });
  });
}

test.describe('Phase 1 Event Photo Gallery (organizer curation, lightbox, takedown, CSP & mobile)', () => {
  test('bulk upload, participants_only privacy, lightbox navigation, takedown approval, public gallery, and zero CSP violations', async ({
    browser,
    request,
  }) => {
    test.setTimeout(90_000);

    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const eventTitle = `FCAJ Photo Gallery E2E ${Date.now()}`;
    const eventId = await apiCreateAndPublishEvent(request, adminAuth, {
      title: eventTitle,
      capacity: 10,
    });

    const participant = await apiRegisterAndVerify(request, {
      email: uniqueEmail('e2e-photo-att'),
      name: 'Photo Participant',
    });
    const participantAuth = await apiLogin(request, participant.email, participant.password);
    await apiApplyAndApproveMember(request, adminAuth, participantAuth, eventId);

    const outsider = await apiRegisterAndVerify(request, {
      email: uniqueEmail('e2e-photo-out'),
      name: 'Photo Outsider',
    });

    const adminCtx = await browser.newContext();
    const outsiderCtx = await browser.newContext();
    const memberCtx = await browser.newContext();
    const publicCtx = await browser.newContext();

    const adminPage = await adminCtx.newPage();
    const outsiderPage = await outsiderCtx.newPage();
    const memberPage = await memberCtx.newPage();
    const publicPage = await publicCtx.newPage();

    await Promise.all([
      attachCspAndErrorGuards(adminPage),
      attachCspAndErrorGuards(outsiderPage),
      attachCspAndErrorGuards(memberPage),
      attachCspAndErrorGuards(publicPage),
      mountCompletedStatusForGallery(outsiderPage, eventId),
      mountCompletedStatusForGallery(memberPage, eventId),
      mountCompletedStatusForGallery(publicPage, eventId),
    ]);

    try {
      // 1. Organizer opens Photos tab, uploads two 320x240 PNGs, sets credit & participants_only
      await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
      await adminPage.goto(`/admin/events/${encodeURIComponent(eventId)}?tab=photos`);
      await expect(adminPage.getByRole('heading', { name: 'Album settings' })).toBeVisible();

      await adminPage.locator('#admin-photo-visibility').selectOption('participants_only');
      await adminPage.locator('#admin-photo-credit').fill('FCAJ Media Crew');
      await adminPage
        .locator('#admin-photo-album-note')
        .fill('Curated meetup snapshots from Da Nang.');
      await adminPage.getByRole('button', { name: 'Save album settings' }).click();
      await expect(adminPage.getByText('Album settings saved.')).toBeVisible();

      const png1 = buildValidPngBuffer(320, 240, 20, 60);
      const png2 = buildValidPngBuffer(320, 240, 90, 120);
      const fileInput = adminPage.locator('input[type="file"]');
      await fileInput.setInputFiles([
        { name: 'keynote.png', mimeType: 'image/png', buffer: png1 },
        { name: 'qa.png', mimeType: 'image/png', buffer: png2 },
      ]);

      await expect(adminPage.getByText('Curated photos (2)')).toBeVisible({ timeout: 20_000 });
      await expect(adminPage.getByText('Uploaded').first()).toBeVisible();
      await assertCleanPage(adminPage, 'admin-photos-upload');

      // Responsive 375px check on admin Photos tab
      await adminPage.setViewportSize({ width: 375, height: 812 });
      await assertNoHorizontalOverflow(adminPage, 'admin-photos-375px');
      await adminPage.setViewportSize({ width: 1440, height: 900 });

      // 2. Non-participant gets hidden gallery on participants_only album
      await loginViaUi(outsiderPage, outsider.email, outsider.password);
      await outsiderPage.goto(`/events/${encodeURIComponent(eventId)}`);
      await expect(outsiderPage.getByRole('heading', { name: 'After this event' })).toBeVisible();
      await expect(outsiderPage.locator('#photos')).toHaveCount(0);
      await assertCleanPage(outsiderPage, 'outsider-participants-only');

      // 3. Approved participant views #photos, opens lightbox, tests download URL & takedown
      await loginViaUi(memberPage, participant.email, participant.password);
      await memberPage.goto(`/events/${encodeURIComponent(eventId)}#photos`);
      await expect(memberPage.getByRole('heading', { name: 'Event photos' })).toBeVisible();
      await expect(memberPage.getByText('Photography by FCAJ Media Crew')).toBeVisible();

      // Open lightbox on photo 1, arrow right to photo 2
      await memberPage.locator('#photos button[aria-label^="Open photo 1"]').click();
      const lightboxDialog = memberPage.locator('dialog[open]').first();
      await expect(lightboxDialog).toBeVisible();
      await expect(
        lightboxDialog.getByRole('heading', { name: 'Photo 1 of 2' }),
      ).toBeVisible();

      const downloadHref = await lightboxDialog
        .getByRole('link', { name: /Download/i })
        .getAttribute('href');
      expect(downloadHref).toContain('?download=1');
      const dlResp = await memberPage.request.get(`${BASE_URL}${downloadHref}`);
      expect(dlResp.status()).toBe(200);
      expect(dlResp.headers()['content-type']).toContain('image/webp');
      expect(dlResp.headers()['content-disposition']).toContain('attachment');

      await lightboxDialog.press('ArrowRight');
      await expect(
        lightboxDialog.getByRole('heading', { name: 'Photo 2 of 2' }),
      ).toBeVisible();

      // Open removal request modal from lightbox
      await lightboxDialog.getByRole('button', { name: /Request removal/i }).click();
      const takedownDialog = memberPage
        .locator('dialog[open]')
        .filter({ hasText: 'Request photo removal' });
      await expect(takedownDialog).toBeVisible();
      await takedownDialog
        .getByLabel(/Reason for removal/i)
        .fill('I am in the background and would like this photo removed.');
      await takedownDialog.getByRole('button', { name: 'Submit request' }).click();
      await expect(memberPage.getByText(/Removal request submitted/i)).toBeVisible();

      // Responsive & CSP checks at 375px, 768px, 1440px for attendee gallery
      for (const vp of [
        { width: 375, height: 812 },
        { width: 768, height: 1024 },
        { width: 1440, height: 900 },
      ]) {
        await memberPage.setViewportSize(vp);
        await assertNoHorizontalOverflow(memberPage, `member-photos-${vp.width}px`);
        await assertCleanPage(memberPage, `member-photos-${vp.width}px`);
      }

      // 4. Organizer sees takedown badge, approves removal, switches album visibility to public
      await adminPage.reload();
      await expect(
        adminPage.locator('[data-slot="status-pill"]', { hasText: 'Pending review' }),
      ).toBeVisible();
      await adminPage.getByRole('button', { name: /Approve & remove/i }).click();
      await expect(adminPage.getByText(/Removal request approved/i)).toBeVisible();
      await expect(adminPage.getByText('Curated photos (1)')).toBeVisible();

      await adminPage.locator('#admin-photo-visibility').selectOption('public');
      await adminPage.getByRole('button', { name: 'Save album settings' }).click();
      await expect(adminPage.getByText('Album settings saved.')).toBeVisible();

      // 5. Public anonymous visitor now sees remaining 1 photo with zero CSP errors
      await publicPage.goto(`/events/${encodeURIComponent(eventId)}#photos`);
      await expect(publicPage.getByRole('heading', { name: 'Event photos' })).toBeVisible();
      await expect(publicPage.getByText('1 photo')).toBeVisible();
      await assertNoHorizontalOverflow(publicPage, 'public-photos-1440px');
      await assertCleanPage(publicPage, 'public-photos-1440px');
    } finally {
      await Promise.all([
        adminCtx.close(),
        outsiderCtx.close(),
        memberCtx.close(),
        publicCtx.close(),
      ]);
    }
  });
});

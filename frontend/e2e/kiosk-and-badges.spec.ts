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

test.describe('P3-F02 Kiosk Mode & Name Badge Export E2E', () => {
  test('enforces kiosk session lock, touch check-in auto-reset PII shielding, PIN unlock, and CSP-safe badge printing', async ({
    browser,
    request,
  }) => {
    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const now = Date.now();

    const eventId = await apiCreateAndPublishEvent(request, adminAuth, {
      title: `Kiosk & Badges E2E ${now.toString(36)}`,
      startsInMinutes: 30,
      capacity: 30,
    });

    const guest1Creds = await apiRegisterAndVerify(request, {
      email: uniqueEmail('kiosk-g1'),
      name: 'Nguyễn Gia Bảo',
    });
    const guest1Auth = await apiLogin(request, guest1Creds.email, guest1Creds.password);
    const g1RegPid = await apiApplyAndApproveMember(request, adminAuth, guest1Auth, eventId);

    const g1TicketResp = await request.get(
      `${BASE_URL}/api/v1/me/participations/${g1RegPid}/ticket`,
      { headers: { Cookie: guest1Auth.cookieHeader } },
    );
    expect(g1TicketResp.status()).toBe(200);
    const g1TicketCode = ((await g1TicketResp.json()) as { ticket_id: string }).ticket_id;

    const guest2Creds = await apiRegisterAndVerify(request, {
      email: uniqueEmail('kiosk-g2'),
      name: 'Tran Thi Hoa',
    });
    const guest2Auth = await apiLogin(request, guest2Creds.email, guest2Creds.password);
    await apiApplyAndApproveMember(request, adminAuth, guest2Auth, eventId);

    const context = await browser.newContext();
    const page = await context.newPage();
    await attachCspAndErrorGuards(page);

    try {
      await loginViaUi(page, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
      await page.goto(`${BASE_URL}/admin/check-in?event=${eventId}`);
      await expect(page.getByRole('link', { name: /Open Kiosk Mode/i })).toBeVisible();

      // Configure Exit PIN (654321), auto-reset = 2s, manual lookup & badge print enabled.
      await page.getByRole('button', { name: 'Kiosk Settings' }).click();
      await page.getByLabel(/Kiosk Exit PIN/i).fill('654321');
      await page.getByLabel(/Result screen auto-reset/i).fill('2');
      await page.getByRole('button', { name: 'Save kiosk settings' }).click();
      await expect(page.getByRole('dialog')).toHaveCount(0);

      // Navigate into Kiosk Mode and lock the session.
      await page.getByRole('link', { name: /Open Kiosk Mode/i }).click();
      await expect(page).toHaveURL(new RegExp(`/admin/check-in/kiosk\\?event=${eventId}`));

      const lockBtn = page.getByRole('button', { name: 'Lock kiosk' });
      const lockBox = await lockBtn.boundingBox();
      expect(lockBox?.height ?? 0).toBeGreaterThanOrEqual(48);
      await lockBtn.click();
      await expect(page.getByText('Kiosk Locked')).toBeVisible();

      // Verify navigating to /admin/users redirects back to kiosk, and API /admin/users returns 403 kiosk_session_locked.
      await page.goto(`${BASE_URL}/admin/users`);
      await expect(page).toHaveURL(new RegExp(`/admin/check-in/kiosk\\?event=${eventId}`));
      const blockedApiRes = await page.evaluate(async () => {
        const res = await fetch('/api/v1/admin/users', { credentials: 'include' });
        const body = await res.json();
        return { status: res.status, error: body.error };
      });
      expect(blockedApiRes).toEqual({ status: 403, error: 'kiosk_session_locked' });

      // Check in guest1 via manual scanner field and verify Welcome screen + auto-reset hides guest PII.
      const ticketField = page.getByLabel(/Focus here for USB barcode scanner/i);
      await ticketField.fill(`EH1:${g1TicketCode}`);
      await page.getByRole('button', { name: 'Check in ticket' }).click();

      await expect(page.getByTestId('kiosk-result-overlay')).toContainText('Welcome, Nguyễn Gia Bảo!');
      await expect(
        page.locator('[role="status"]', { hasText: 'Checked in Nguyễn Gia Bảo' }),
      ).toHaveCount(1);
      await expect(page.getByTestId('kiosk-result-overlay')).toHaveCount(0, { timeout: 6000 });

      // Masked guest lookup for guest2 (<3 chars yields no results; 3+ chars displays masked email and admits).
      await page.getByRole('button', { name: 'Find guest by name' }).click();
      const lookupDialog = page.getByRole('dialog', { name: /Find guest by name/i });
      const lookupInput = lookupDialog.getByLabel(/Search name/i);
      await lookupInput.fill('Hoa');
      await expect(lookupDialog.getByText('Tran Thi Hoa')).toBeVisible();
      await expect(page.getByText(guest2Creds.email)).toHaveCount(0);
      await lookupDialog.getByRole('button', { name: 'Check in', exact: true }).first().click();
      await expect(page.getByTestId('kiosk-result-overlay')).toContainText('Welcome, Tran Thi Hoa!');
      await page.getByRole('button', { name: 'Next guest' }).click();

      // Responsive zero-overflow check on Kiosk page across mobile, tablet, and desktop.
      for (const viewport of [
        { width: 375, height: 812 },
        { width: 768, height: 1024 },
        { width: 1440, height: 900 },
      ]) {
        await page.setViewportSize(viewport);
        await assertNoHorizontalOverflow(page, `/admin/check-in/kiosk (${viewport.width}px)`);
      }

      // Unlock session with configured PIN via keypad.
      await page.getByRole('button', { name: 'Unlock kiosk' }).click();
      const unlockDialog = page.getByRole('dialog', { name: /Unlock Kiosk/i });
      for (const d of ['6', '5', '4', '3', '2', '1']) {
        await unlockDialog.getByRole('button', { name: d, exact: true }).click();
      }
      await unlockDialog.getByRole('button', { name: 'Unlock kiosk', exact: true }).click();
      await expect(page).toHaveURL(new RegExp(`/admin/check-in\\?event=${eventId}`));

      // Now open Name Badge print preview on Event Detail and test @media print under strict CSP.
      await page.goto(`${BASE_URL}/admin/events/${eventId}`);
      await page.getByRole('button', { name: 'Print Name Badges' }).click();
      await expect(page.getByTestId('badge-sheet-renderer')).toBeVisible();
      await expect(page.getByText('Nguyễn Gia Bảo').first()).toBeVisible();

      await page.getByLabel(/Print sheet \/ label/i).selectOption('thermal_100x62');
      await expect(page.getByTestId('badge-sheet-renderer')).toHaveAttribute(
        'data-badge-layout',
        'thermal_100x62',
      );

      await page.emulateMedia({ media: 'print' });
      await expect(page.getByTestId('badge-print-portal')).toBeVisible();
      await page.emulateMedia({ media: 'screen' });

      // Ensure bootstrap/session remains healthy for admin teardown check.
      const bootRes = await page.evaluate(async () => {
        const res = await fetch('/api/v1/auth/bootstrap', { credentials: 'include' });
        return res.status;
      });
      expect(bootRes).toBe(200);
      await assertCleanPage(page, 'kiosk and badges E2E');
    } finally {
      await context.close();
    }
  });
});

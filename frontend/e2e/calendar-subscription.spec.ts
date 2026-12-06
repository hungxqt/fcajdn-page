import { expect, test } from '@playwright/test';
import {
  apiRegisterAndVerify,
  assertCleanPage,
  assertNoHorizontalOverflow,
  attachCspAndErrorGuards,
  BASE_URL,
  loginViaUi,
  uniqueEmail,
} from './helpers';

test.describe('Calendar subscription flows (P4-F07)', () => {
  test('public feed returns VTIMEZONE + deterministic ETag/304, discovery dialog opens cleanly, and member personal feed rotate/prefs/revoke work end-to-end', async ({
    page,
    request,
  }) => {
    await attachCspAndErrorGuards(page);

    // 1. Verify public .ics feed headers, VTIMEZONE, and 304 ETag negotiation.
    const publicResp = await request.get(`${BASE_URL}/api/v1/events/feed.ics`);
    expect(publicResp.status()).toBe(200);
    const etag = publicResp.headers().etag;
    expect(etag).toBeTruthy();
    const publicIcs = await publicResp.text();
    expect(publicIcs).toContain('BEGIN:VTIMEZONE');
    expect(publicIcs).toContain('TZID:Asia/Ho_Chi_Minh');
    expect(publicIcs).toContain('X-WR-TIMEZONE:Asia/Ho_Chi_Minh');

    const cachedResp = await request.get(`${BASE_URL}/api/v1/events/feed.ics`, {
      headers: { 'If-None-Match': etag },
    });
    expect(cachedResp.status()).toBe(304);

    // 2. Public EventsDiscoveryPage Subscribe dialog works cleanly without CSP violations.
    await page.goto(`${BASE_URL}/events`, { waitUntil: 'networkidle' });
    await page.getByRole('button', { name: /Subscribe \(\.ics\)/i }).click();
    await expect(page.getByRole('link', { name: /Apple Calendar/i })).toHaveAttribute(
      'href',
      /^webcal:\/\//,
    );
    await expect(page.getByRole('link', { name: /Google Calendar/i })).toHaveAttribute(
      'href',
      /calendar\.google\.com\/calendar\/r\?cid=/,
    );
    await expect(page.getByRole('link', { name: /Outlook Web/i })).toHaveAttribute(
      'href',
      /outlook\.live\.com\/calendar\/0\/addfromweb/,
    );
    await page.keyboard.press('Escape');
    await assertCleanPage(page, '/events subscribe dialog');
    await assertNoHorizontalOverflow(page, '/events');

    // 3. Authenticated user generates/rotates personal feed, saves preferences, fetches 200->304, and revokes token.
    const member = await apiRegisterAndVerify(request, {
      email: uniqueEmail('cal-e2e'),
      name: 'Calendar Subscriber',
    });
    await loginViaUi(page, member.email, member.password);

    await page.goto(`${BASE_URL}/me/engagement`, { waitUntil: 'networkidle' });
    await page.getByRole('button', { name: /Generate private URL/i }).click();

    const urlCode = page.locator('code').filter({ hasText: '/api/v1/calendar/me/' }).first();
    await expect(urlCode).toBeVisible();
    const rawFeedUrl = (await urlCode.textContent())?.trim() ?? '';
    expect(rawFeedUrl).toContain('/api/v1/calendar/me/');

    const privatePath = new URL(rawFeedUrl, BASE_URL).pathname;
    const privResp = await request.get(`${BASE_URL}${privatePath}`);
    expect(privResp.status()).toBe(200);
    expect(privResp.headers()['cache-control']).toBe('private, no-cache');
    const privEtag = privResp.headers().etag;
    expect(privEtag).toBeTruthy();

    const priv304 = await request.get(`${BASE_URL}${privatePath}`, {
      headers: { 'If-None-Match': privEtag },
    });
    expect(priv304.status()).toBe(304);

    // Update reminder alert preference & reload to confirm persistence.
    await page.getByLabel(/Default event reminder/i).selectOption('30');
    await expect(page.getByText(/Calendar feed preferences updated/i)).toBeVisible();
    await page.reload({ waitUntil: 'networkidle' });
    await expect(page.getByLabel(/Default event reminder/i)).toHaveValue('30');

    // Revoke private feed URL via confirmation dialog -> immediate 404 on old feed URL.
    await page.getByRole('button', { name: /Revoke URL/i }).click();
    const dialogRevokeBtn = page.locator('dialog[open]').getByRole('button', { name: 'Revoke URL' });
    await dialogRevokeBtn.click();
    await expect(page.getByText('Revoked', { exact: true })).toBeVisible();

    const revokedFeedResp = await request.get(`${BASE_URL}${privatePath}`);
    expect(revokedFeedResp.status()).toBe(404);

    await assertCleanPage(page, '/me/engagement');
    await assertNoHorizontalOverflow(page, '/me/engagement');
  });
});

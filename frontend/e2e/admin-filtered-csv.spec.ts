import { readFile } from 'node:fs/promises';
import { expect, test, type APIRequestContext, type Download, type Page } from '@playwright/test';
import type { AttendeeListResponse } from '../src/types/api';
import {
  BASE_URL,
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  apiApplyAndApproveMember,
  apiCreateAndPublishEvent,
  apiLogin,
  assertCleanPage,
  assertNoHorizontalOverflow,
  attachCspAndErrorGuards,
  loginViaUi,
  type ApiSession,
} from './helpers';
import { applyForEvent, createApplicant } from './registration-fixtures';

const search = 'Đà Nẵng';
const reason = 'Tôi muốn tham dự để tìm hiểu thêm về điện toán đám mây.';
const columns = [
  'name', 'email', 'participation_type', 'status', 'effective_status',
  'topic_title', 'ticket_code', 'checked_in_at', 'registered_at',
];

function waitForRoster(page: Page, path: string, query: Record<string, string>) {
  const expected = new URLSearchParams(query);
  expected.sort();
  return page.waitForResponse((response) => {
    const url = new URL(response.url());
    url.searchParams.sort();
    return url.pathname === path && url.searchParams.toString() === expected.toString() &&
      response.request().method() === 'GET' && response.ok();
  });
}

async function review(
  request: APIRequestContext,
  admin: ApiSession,
  registrationId: string,
  action: 'approve' | 'reject' | 'revoke',
) {
  const response = await request.post(
    `${BASE_URL}/api/v1/admin/registrations/${registrationId}/${action}`,
    { headers: admin.headers, data: { review_note: 'E2E fixture moderation.' } },
  );
  expect(response.ok(), `${action} fixture registration: ${response.status()}`).toBeTruthy();
}

async function readRoster(download: Download, eventId: string) {
  expect(download.suggestedFilename()).toBe(`event-${eventId}-registrations.csv`);
  expect(await download.failure()).toBeNull();
  const file = await download.path();
  const bytes = await readFile(file);
  expect([...bytes.subarray(0, 3)]).toEqual([0xef, 0xbb, 0xbf]);
  const text = new TextDecoder('utf-8', { fatal: true }).decode(bytes.subarray(3));
  const [header, ...lines] = text.split('\r\n');
  expect(header.split(',')).toEqual(columns);
  expect(lines.pop()).toBe('');
  const rows = lines.map((line) => {
    // Each match includes the preceding delimiter, so malformed quoted fields leave unmatched text.
    const fields = [...line.matchAll(/(?:^|,)("(?:[^"]|"")*"|[^",]*)(?=,|$)/g)];
    expect(fields.map(([field]) => field).join('') === line, 'CSV row parses completely').toBe(true);
    expect(fields.length).toBe(columns.length);
    return fields.map(([, value]) =>
      value.startsWith('"') ? value.slice(1, -1).replaceAll('""', '"') : value
    );
  });
  expect(text.includes('"Đà Nẵng, ""Nhóm 1"""'), 'Quoted Unicode name is escaped').toBe(true);
  return rows.map(([name, email, participationType, status, effectiveStatus]) =>
    ({ name, email, participationType, status, effectiveStatus })
  );
}

test('exports all matching attendee pages after confirmation and refreshes a stale count', async ({
  page,
  request,
}) => {
  test.setTimeout(90_000);
  const admin = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
  const eventId = await apiCreateAndPublishEvent(request, admin, {
    title: `E2E filtered attendee export ${Date.now()}`,
    capacity: 50,
    startsInMinutes: 36 * 60,
  });
  const path = `/api/v1/admin/events/${eventId}/registrations`;
  const exportPath = `${path}.csv`;
  const names = Array.from({ length: 17 }, (_, i) =>
    i === 13 ? 'E2E Ngoài phạm vi' : `${search}, "Nhóm ${i + 1}"`
  );
  const members = [];
  for (let start = 0; start < names.length; start += 4) {
    members.push(...await Promise.all(names.slice(start, start + 4).map((name) =>
      createApplicant(request, 'e2e-filtered-csv', name)
    )));
  }
  const matching = members.slice(0, 11);
  const [late, unconfirmed, outsideSearch, rejected, canceled, revoked] = members.slice(11);
  const setLeadHours = async (hours: number) => {
    const response = await request.patch(`${BASE_URL}/api/v1/admin/events/${eventId}`, {
      headers: admin.headers,
      data: { rsvp_reconfirmation_enabled: true, rsvp_reconfirmation_lead_hours: hours },
    });
    expect(response.ok(), `Set RSVP lead hours: ${response.status()}`).toBeTruthy();
  };

  // The first approval is outside the RSVP window; subsequent approvals are inside.
  await setLeadHours(24);
  const unconfirmedId = await apiApplyAndApproveMember(request, admin, unconfirmed.session, eventId);
  await setLeadHours(48);
  const matchingIds = [];
  for (const member of matching) {
    matchingIds.push(await apiApplyAndApproveMember(request, admin, member.session, eventId));
  }
  const otherEvent = await apiCreateAndPublishEvent(request, admin, {
    title: `E2E out-of-scope attendee export ${Date.now()}`,
  });
  await apiApplyAndApproveMember(request, admin, matching[0].session, otherEvent);
  const revokedRegistration = await applyForEvent(request, revoked.session, eventId, reason);
  await review(request, admin, revokedRegistration.id, 'approve');
  await review(request, admin, revokedRegistration.id, 'revoke');
  const lateRegistration = await applyForEvent(request, late.session, eventId, reason);
  await apiApplyAndApproveMember(request, admin, outsideSearch.session, eventId);
  const rejectedRegistration = await applyForEvent(request, rejected.session, eventId, reason);
  await review(request, admin, rejectedRegistration.id, 'reject');
  const canceledRegistration = await applyForEvent(request, canceled.session, eventId, reason);
  const cancel = await request.post(`${BASE_URL}/api/v1/me/registrations/${canceledRegistration.id}/cancel`, {
    headers: canceled.session.headers,
  });
  expect(cancel.ok(), `Cancel fixture registration: ${cancel.status()}`).toBeTruthy();

  // Keep live updates from closing the open dialog before the export reaches the count guard.
  await page.route('**/api/v1/events/stream?*', (route) => route.fulfill({ status: 204 }));
  await attachCspAndErrorGuards(page);
  const exports: string[] = [];
  const downloads: Download[] = [];
  page.on('request', (req) => {
    if (new URL(req.url()).pathname === exportPath) exports.push(req.url());
  });
  page.on('download', (download) => downloads.push(download));

  await loginViaUi(page, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
  await page.goto(`/admin/events/${eventId}?tab=attendees`);
  const status = page.getByLabel('Status', { exact: true });
  const rsvp = page.getByLabel('Reconfirmation', { exact: true });
  const sort = page.getByLabel('Sort by', { exact: true });
  const scope = page.getByRole('region', { name: 'Export roster' });
  await expect(status).toBeVisible();
  expect(await status.locator('option').evaluateAll((options) =>
    options.map((option) => (option as HTMLOptionElement).value).sort()
  )).toEqual(['cancelled', 'pending', 'registered', 'rejected', 'revoked']);

  const baseQuery = { q: search, sort: '-applied_at', page: '1', page_size: '10' };
  await status.selectOption('pending');
  const pending = waitForRoster(page, path, { ...baseQuery, status: 'pending' });
  await page.getByRole('searchbox', { name: 'Search attendees by name or email' }).fill(search);
  expect((await (await pending).json() as AttendeeListResponse).data.map(({ id }) => id))
    .toEqual([lateRegistration.id]);
  await expect(scope.getByRole('button', { name: 'Export filtered CSV (1)', exact: true })).toBeEnabled();

  const stale = waitForRoster(page, path, { ...baseQuery, status: 'pending', stale_hours: '48' });
  await page.getByRole('button', { name: 'Pending > 48h', exact: true }).click();
  const staleRoster = await (await stale).json() as AttendeeListResponse;
  expect(staleRoster.data).toEqual([]);
  expect(staleRoster.meta.total_items).toBe(0);
  await expect(scope.getByRole('button', { name: 'Export filtered CSV (0)', exact: true })).toBeDisabled();

  for (const [value, expectedIds] of [
    ['rejected', [rejectedRegistration.id]],
    ['cancelled', [canceledRegistration.id]],
    ['revoked', [revokedRegistration.id]],
  ] as const) {
    const response = waitForRoster(page, path, { ...baseQuery, status: value });
    await status.selectOption(value);
    const roster = await (await response).json() as AttendeeListResponse;
    expect(roster.data.map(({ id }) => id)).toEqual(expectedIds);
  }

  const approved = waitForRoster(page, path, { ...baseQuery, status: 'registered', sort: 'applied_at' });
  await status.selectOption('registered');
  await expect(status.locator('option:checked')).toHaveText(/^Approved\b/);
  await sort.selectOption('applied_at');
  const approvedRoster = await (await approved).json() as AttendeeListResponse;
  expect(approvedRoster.meta.total_items).toBe(12);
  expect(approvedRoster.data[0]).toMatchObject({ id: unconfirmedId, status: 'registered' });
  expect(approvedRoster.data[0].reconfirmation_status).not.toBe('confirmed');

  const filters = { status: 'registered', q: search, sort: 'applied_at', reconfirmation_status: 'confirmed' };
  const denied = await request.get(BASE_URL + exportPath, {
    headers: matching[0].session.headers,
    params: { ...filters, expected_count: 11 },
  });
  expect(denied.status()).toBe(403);

  const newest = waitForRoster(page, path, { ...baseQuery, ...filters, sort: '-applied_at' });
  await sort.selectOption('-applied_at');
  await rsvp.selectOption('confirmed');
  const newestPage = await (await newest).json() as AttendeeListResponse;
  expect(newestPage.data.map(({ id }) => id)).toEqual([...matchingIds].reverse().slice(0, 10));

  const first = waitForRoster(page, path, { ...baseQuery, ...filters });
  await sort.selectOption('applied_at');
  const firstPage = await (await first).json() as AttendeeListResponse;
  expect(firstPage.meta).toMatchObject({ page: 1, page_size: 10, total_pages: 2, total_items: 11 });
  expect(firstPage.data.map(({ id }) => id)).toEqual(matchingIds.slice(0, 10));
  expect(firstPage.data.map(({ status, reconfirmation_status }) => [status, reconfirmation_status]))
    .toEqual(Array.from({ length: 10 }, () => ['registered', 'confirmed']));

  const secondQuery = { ...filters, page: '2', page_size: '10' };
  const second = waitForRoster(page, path, secondQuery);
  await page.getByRole('group', { name: 'Top pagination, page 1 of 2' })
    .getByRole('button', { name: 'Next', exact: true }).click();
  const secondPage = await (await second).json() as AttendeeListResponse;
  expect(secondPage.meta).toMatchObject({ page: 2, page_size: 10, total_pages: 2, total_items: 11 });
  expect(secondPage.data.map(({ id }) => id)).toEqual(matchingIds.slice(10));

  const dialog = page.getByRole('dialog', { name: 'Export filtered registrations' });
  const openExport = async (count: number) => {
    await scope.getByRole('button', { name: `Export filtered CSV (${count})`, exact: true }).click();
    await expect(dialog.getByText(`Download ${count} matching registrations across all pages.`)).toBeVisible();
    for (const label of ['Approved', 'Seat confirmed', search, 'Oldest first']) {
      await expect(dialog.getByText(label, { exact: true })).toBeVisible();
    }
  };

  await openExport(11);
  await dialog.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(dialog).toBeHidden();
  expect(exports).toHaveLength(0);
  expect(downloads).toHaveLength(0);

  await openExport(11);
  // Mutate the real database after the browser sends its confirmed count and before Rust handles it.
  await page.route((url) => url.pathname === exportPath, async (route) => {
    await review(request, admin, lateRegistration.id, 'approve');
    await route.continue();
  }, { times: 1 });
  const conflict = page.waitForResponse((res) => new URL(res.url()).pathname === exportPath);
  const refreshed = waitForRoster(page, path, secondQuery);
  await dialog.getByRole('button', { name: 'Download CSV' }).click();
  const conflictResponse = await conflict;
  expect(conflictResponse.status()).toBe(409);
  expect(await conflictResponse.json()).toMatchObject({ error: 'export_count_changed' });
  const refreshedPage = await (await refreshed).json() as AttendeeListResponse;
  expect(refreshedPage.meta.total_items).toBe(12);
  expect(refreshedPage.data.map(({ id }) => id)).toEqual([matchingIds[10], lateRegistration.id]);
  await expect(dialog).toBeHidden();
  await expect(scope.getByRole('alert')).toContainText('Review the updated count and confirm the export again.');
  expect(downloads).toHaveLength(0);
  expect(exports).toHaveLength(1);

  await page.setViewportSize({ width: 375, height: 812 });
  await openExport(12);
  await assertNoHorizontalOverflow(page, 'filtered CSV confirmation on mobile');
  expect(exports).toHaveLength(1);
  const download = page.waitForEvent('download');
  const success = page.waitForResponse((res) => new URL(res.url()).pathname === exportPath);
  await dialog.getByRole('button', { name: 'Download CSV' }).click();
  const successResponse = await success;
  expect(successResponse.status()).toBe(200);
  expect(successResponse.headers()['content-type']).toMatch(/^text\/csv(?:;|$)/);
  const data = await readRoster(await download, eventId);
  expect(data).toEqual([...matching, late].map(({ name, email }) => ({
    name, email, participationType: 'attendee', status: 'registered', effectiveStatus: 'registered',
  })));
  expect(exports.map((url) => Object.fromEntries(new URL(url).searchParams))).toEqual([
    { ...filters, expected_count: '11' },
    { ...filters, expected_count: '12' },
  ]);
  expect(downloads).toHaveLength(1);
  await expect(dialog).toBeHidden();
  await assertNoHorizontalOverflow(page, 'filtered attendee export on mobile');
  await assertCleanPage(page, 'admin filtered CSV export');
});

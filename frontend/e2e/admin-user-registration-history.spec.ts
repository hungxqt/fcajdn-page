import { expect, test, type Page } from '@playwright/test';
import type { ListResponse } from '../src/types/api';
import type { UserRegistrationHistoryItemView } from '../src/types/generated/UserRegistrationHistoryItemView';
import {
  BASE_URL,
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  apiCreateAndPublishEvent,
  apiLogin,
  assertCleanPage,
  assertNoHorizontalOverflow,
  attachCspAndErrorGuards,
  loginViaUi,
} from './helpers';
import { applyForEvent, createApplicant } from './registration-fixtures';

type RegistrationHistory = ListResponse<UserRegistrationHistoryItemView>;

function waitForHistory(page: Page, path: string, number: number) {
  const query = new URLSearchParams({ page: String(number), page_size: '20' });
  return page.waitForResponse((response) => {
    const url = new URL(response.url());
    url.searchParams.sort();
    return url.pathname === path && url.searchParams.toString() === query.toString() &&
      response.request().method() === 'GET' && response.ok();
  });
}

test('shows each registration attempt, full reasons and participation links across independently paginated history', async ({
  page,
  request,
}) => {
  test.setTimeout(90_000);
  const admin = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
  const member = await createApplicant(request, 'e2e-registration-history', 'E2E Registration History');
  const userId = member.session.userId;
  const userPath = `/admin/users/${userId}`;
  const historyPath = `/api/v1${userPath}/registrations`;
  const attendancePath = `/api/v1${userPath}/attendance`;
  const stamp = Date.now();
  const oldestTitle = `E2E registration history first event ${stamp}`;
  const oldestEvent = await apiCreateAndPublishEvent(request, admin, { title: oldestTitle });
  const oldest = await applyForEvent(request, member.session, oldestEvent, 'Lý do đăng ký sự kiện đầu tiên.');
  const titles = Array.from({ length: 17 }, (_, i) => `E2E registration history event ${stamp} / ${i + 1}`);
  const additionalIds = [];
  for (let start = 0; start < titles.length; start += 4) {
    const batch = await Promise.all(titles.slice(start, start + 4).map(async (title) => {
      const eventId = await apiCreateAndPublishEvent(request, admin, { title });
      return (await applyForEvent(request, member.session, eventId, 'Tôi muốn tham gia buổi chia sẻ kỹ thuật.')).id;
    }));
    additionalIds.push(...batch);
  }

  const retryTitle = `E2E registration history reapply ${stamp}`;
  const otherTitle = `E2E registration history approved ${stamp}`;
  const [retryEvent, otherEvent] = await Promise.all([
    apiCreateAndPublishEvent(request, admin, { title: retryTitle }),
    apiCreateAndPublishEvent(request, admin, { title: otherTitle }),
  ]);
  const formerReason = 'Lý do ban đầu khi đăng ký buổi chia sẻ.';
  const approvedReason = 'Tôi muốn tham dự sự kiện thứ hai để trao đổi về AWS.';
  const finalLine = 'Dòng cuối chứa tiếng Việt và dấu câu, “sẵn sàng”.';
  const longReason = [
    'Tôi đăng ký lại để tìm hiểu về kiến trúc đám mây ở Đà Nẵng.',
    'Tôi muốn trao đổi với cộng đồng về cách vận hành hệ thống.',
    'ễ'.repeat(210),
    finalLine,
  ].join('\n');
  const former = await applyForEvent(request, member.session, retryEvent, formerReason);
  const cancel = await request.post(`${BASE_URL}/api/v1/me/registrations/${former.id}/cancel`, {
    headers: member.session.headers,
    data: { reason: 'Lý do hủy riêng tư, không phải lý do đăng ký.' },
  });
  expect(cancel.ok(), `Cancel first attempt: ${cancel.status()}`).toBeTruthy();
  const other = await applyForEvent(request, member.session, otherEvent, approvedReason);
  const approve = await request.post(`${BASE_URL}/api/v1/admin/registrations/${other.id}/approve`, {
    headers: admin.headers,
    data: {},
  });
  expect(approve.ok(), `Approve second event: ${approve.status()}`).toBeTruthy();
  const latest = await applyForEvent(request, member.session, retryEvent, longReason);
  expect(latest.id).not.toBe(former.id);

  await page.setViewportSize({ width: 1440, height: 900 });
  await attachCspAndErrorGuards(page);
  await loginViaUi(page, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
  const attendanceQueries: URLSearchParams[] = [];
  page.on('request', (req) => {
    const url = new URL(req.url());
    if (url.pathname === attendancePath) attendanceQueries.push(url.searchParams);
  });
  const initial = waitForHistory(page, historyPath, 1);
  await page.goto(userPath);
  const initialResponse = await initial;
  const firstPage = await initialResponse.json() as RegistrationHistory;
  const recent = [
    { id: latest.id, eventId: retryEvent, title: retryTitle, reason: longReason, status: 'pending', label: 'Pending review' },
    { id: other.id, eventId: otherEvent, title: otherTitle, reason: approvedReason, status: 'registered', label: 'Approved' },
    { id: former.id, eventId: retryEvent, title: retryTitle, reason: formerReason, status: 'cancelled', label: 'Canceled' },
  ];
  expect(firstPage.meta).toEqual({ page: 1, page_size: 20, total_pages: 2, total_items: 21 });
  expect(firstPage.data.map(({ registration_id }) => registration_id).sort())
    .toEqual([...recent.map(({ id }) => id), ...additionalIds].sort());
  const history = page.getByRole('region', { name: 'Registration history', exact: true });
  const table = history.getByRole('table');
  const desktopRows = table.getByRole('row').filter({ has: page.getByRole('cell') });
  await expect(desktopRows).toHaveCount(20);
  await expect(table.getByRole('link', { name: retryTitle, exact: true })).toHaveCount(2);
  for (const [i, entry] of recent.entries()) {
    const registration = firstPage.data[i];
    expect(registration).toMatchObject({
      registration_id: entry.id,
      event: { id: entry.eventId, title: entry.title, status: 'published' },
      reason: entry.reason,
      status: entry.status,
      can_view_application: true,
    });
    expect(Number.isFinite(Date.parse(registration.applied_at))).toBe(true);
    const row = desktopRows.nth(i);
    await expect(row.getByRole('link', { name: entry.title, exact: true }))
      .toHaveAttribute('href', `/admin/events/${entry.eventId}`);
    await expect(row.getByRole('cell', { name: entry.label, exact: true })).toBeVisible();
    await expect(row.locator('time')).toHaveAttribute('datetime', registration.applied_at);
    await expect(row.locator('time')).toHaveText(/\d{2}\/\d{2}\/\d{4}, \d{2}:\d{2} [AP]M/);
    await expect(row.getByRole('link', { name: 'View application' }))
      .toHaveAttribute('href', `/admin/registrations/${entry.id}`);
  }
  await expect(desktopRows.nth(1).getByText(approvedReason, { exact: true })).toBeVisible();
  await expect(desktopRows.nth(2).getByText(formerReason, { exact: true })).toBeVisible();

  const desktopReason = desktopRows.nth(0);
  const expand = desktopReason.getByRole('button', { name: 'Show full reason' });
  await expect(expand).toHaveAttribute('aria-expanded', 'false');
  await expect(desktopReason.getByText(finalLine, { exact: false })).toHaveCount(0);
  await expand.click();
  await expect(desktopReason.getByText(longReason, { exact: true })).toBeVisible();
  const collapse = desktopReason.getByRole('button', { name: 'Show less' });
  await expect(collapse).toHaveAttribute('aria-expanded', 'true');
  await collapse.click();
  await expect(expand).toHaveAttribute('aria-expanded', 'false');
  await expect(desktopReason.getByText(finalLine, { exact: false })).toHaveCount(0);
  await assertNoHorizontalOverflow(page, 'desktop registration history');

  // Attendance has its own query and stays on page one as registration history moves to page two.
  const outcome = page.getByLabel('Filter attendance results');
  const attendance = page.waitForResponse((response) => {
    const url = new URL(response.url());
    return url.pathname === attendancePath && url.searchParams.get('outcome') === 'no_show' && response.ok();
  });
  await outcome.selectOption('no_show');
  const attendanceResponse = await attendance;
  expect(Object.fromEntries(new URL(attendanceResponse.url()).searchParams)).toEqual({
    outcome: 'no_show', page: '1', page_size: '20',
  });
  const attendanceRequestCount = attendanceQueries.length;

  const pageTwo = waitForHistory(page, historyPath, 2);
  await history.getByRole('group', { name: 'Top pagination, page 1 of 2' })
    .getByRole('button', { name: 'Next', exact: true }).click();
  const secondPage = await (await pageTwo).json() as RegistrationHistory;
  expect(secondPage.meta).toEqual({ page: 2, page_size: 20, total_pages: 2, total_items: 21 });
  expect(secondPage.data.map(({ registration_id }) => registration_id)).toEqual([oldest.id]);
  await expect(desktopRows).toHaveCount(1);
  await expect(desktopRows.getByRole('link', { name: oldestTitle, exact: true })).toBeVisible();
  await expect(outcome).toHaveValue('no_show');
  expect(attendanceQueries).toHaveLength(attendanceRequestCount);

  // Legacy rows without an application are unreachable through the public fixture APIs.
  // Preserve the Rust response, replacing only the two legacy-specific fields for this one row.
  await page.route((url) => url.pathname === historyPath && url.searchParams.get('page') === '2', async (route) => {
    const response = await route.fetch();
    const body = await response.json() as RegistrationHistory;
    body.data[0] = { ...body.data[0], reason: null, can_view_application: false };
    await route.fulfill({ response, json: body });
  }, { times: 1 });

  await page.setViewportSize({ width: 375, height: 812 });
  const records = history.getByRole('list', { name: 'Registration records' });
  const pageOne = waitForHistory(page, historyPath, 1);
  await history.getByRole('group', { name: 'Top pagination, page 2 of 2' })
    .getByRole('button', { name: 'Previous', exact: true }).click();
  await pageOne;
  await expect(records.getByRole('listitem')).toHaveCount(20);
  const mobileLatest = records.getByRole('listitem').first();
  await expect(mobileLatest.getByRole('link', { name: retryTitle, exact: true })).toBeVisible();
  await mobileLatest.getByRole('button', { name: 'Show full reason' }).click();
  await expect(mobileLatest.getByText(longReason, { exact: true })).toBeVisible();
  await assertNoHorizontalOverflow(page, 'mobile history with a long expanded Unicode reason');
  await assertCleanPage(page, 'mobile registration history');

  await history.getByRole('group', { name: 'Top pagination, page 1 of 2' })
    .getByRole('button', { name: 'Next', exact: true }).click();
  const legacy = records.getByRole('listitem').filter({ hasText: oldestTitle });
  await expect(legacy.getByText('No reason saved', { exact: true })).toBeVisible();
  await expect(legacy.getByRole('link', { name: 'View application' })).toHaveCount(0);
  await expect(legacy.getByRole('link', { name: oldestTitle, exact: true }))
    .toHaveAttribute('href', `/admin/events/${oldestEvent}`);
  await assertNoHorizontalOverflow(page, 'mobile legacy history row');

  await history.getByRole('group', { name: 'Top pagination, page 2 of 2' })
    .getByRole('button', { name: 'Previous', exact: true }).click();
  await mobileLatest.getByRole('link', { name: 'View application' }).click();
  await expect(page).toHaveURL(`/admin/registrations/${latest.id}`);
  await expect(page.getByText(longReason, { exact: true }).first()).toBeVisible();
  await assertCleanPage(page, 'application opened via registration history');
});

test('denies members and allows admins to retry a failed request before showing an empty history', async ({
  browser,
  page,
  request,
}) => {
  const member = await createApplicant(request, 'e2e-empty-registration-history', 'E2E Empty Registration History');
  const userPath = `/admin/users/${member.session.userId}`;
  const historyPath = `/api/v1${userPath}/registrations`;
  const denied = await request.get(`${BASE_URL}${historyPath}`, {
    headers: member.session.headers,
    params: { page: 1, page_size: 20 },
  });
  expect(denied.status()).toBe(403);

  const memberContext = await browser.newContext();
  try {
    const memberPage = await memberContext.newPage();
    await attachCspAndErrorGuards(memberPage);
    await loginViaUi(memberPage, member.email, member.password);
    const historyRequests: string[] = [];
    memberPage.on('request', (req) => {
      if (new URL(req.url()).pathname === historyPath) historyRequests.push(req.url());
    });
    await memberPage.goto(userPath);
    await expect(memberPage.getByText('Access denied', { exact: true })).toBeVisible();
    await expect(memberPage.getByRole('heading', { name: 'Registration history' })).toHaveCount(0);
    expect(historyRequests).toHaveLength(0);
    await assertCleanPage(memberPage, 'member registration history access guard');
  } finally {
    await memberContext.close();
  }

  await attachCspAndErrorGuards(page);
  await loginViaUi(page, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
  await page.route((url) => url.pathname === historyPath, (route) =>
    route.fulfill({ status: 500, json: { error: 'internal_error' } }),
  { times: 1 });
  await page.goto(userPath);
  const history = page.getByRole('region', { name: 'Registration history', exact: true });
  await expect(history.getByRole('alert')).toContainText('Could not load registration history');
  await expect(history.getByText('No registration history yet', { exact: true })).toHaveCount(0);
  const retried = waitForHistory(page, historyPath, 1);
  await history.getByRole('button', { name: 'Try again' }).click();
  expect(await (await retried).json()).toEqual({
    data: [],
    meta: { page: 1, page_size: 20, total_items: 0, total_pages: 0 },
  });
  await expect(history.getByText('No registration history yet', { exact: true })).toBeVisible();
  await expect(history.getByRole('alert')).toHaveCount(0);
  await assertCleanPage(page, 'admin empty registration history after retry');
});

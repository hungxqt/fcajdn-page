import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import {
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  apiCreateAndPublishEvent,
  apiLogin,
  assertCleanPage,
  assertNoHorizontalOverflow,
  attachCspAndErrorGuards,
  loginViaUi,
  type ApiSession,
} from './helpers';
import { applyForEvent, createApplicant } from './registration-fixtures';

const overlapPath = '/api/v1/admin/analytics/event-overlap';

async function register(
  request: APIRequestContext,
  admin: ApiSession,
  attendee: ApiSession,
  eventId: string,
) {
  const { id } = await applyForEvent(request, attendee, eventId, 'Tôi muốn tham gia buổi chia sẻ này.');
  const approval = await request.post(`/api/v1/admin/registrations/${id}/approve`, {
    headers: admin.headers,
    data: {},
  });
  expect(approval.ok()).toBeTruthy();

  // Return a deferred check-in so the admin can refresh an already open comparison.
  return async () => {
    const ticket = await request.get(`/api/v1/me/participations/${id}/ticket`, {
      headers: attendee.headers,
    });
    expect(ticket.ok()).toBeTruthy();
    const checkIn = await request.post(`/api/v1/admin/events/${eventId}/check-ins`, {
      headers: admin.headers,
      data: { method: 'manual', ticket_id: (await ticket.json()).ticket_id },
    });
    expect(checkIn.status()).toBe(201);
  };
}

async function selectEvents(page: Page, titleA: string, titleB: string) {
  const picker = page.getByRole('dialog');
  await page.getByRole('button', { name: 'Choose event A' }).click();
  await picker.getByRole('searchbox').fill(titleA);
  await picker.getByRole('button', { name: titleA }).click();
  await page.getByRole('button', { name: 'Choose event B' }).click();
  await picker.getByRole('searchbox').fill(titleA);
  await expect(picker.getByRole('button', { name: titleA })).toBeDisabled();
  await picker.getByRole('searchbox').fill(titleB);
  await picker.getByRole('button', { name: titleB }).click();
}

test('global admins can compare check-ins and registrations across two events', async ({
  browser, page, request,
}) => {
  test.setTimeout(90_000);
  const admin = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
  const suffix = Date.now();
  const titleA = `Overlap A ${suffix}`;
  const titleB = `Overlap B ${suffix}`;
  const [eventA, eventB] = await Promise.all([titleA, titleB].map((title) =>
    apiCreateAndPublishEvent(request, admin, { title, startsInMinutes: 20 }),
  ));
  const shared = await createApplicant(request, 'shared', 'An Nguyễn');
  const onlyA = await createApplicant(request, 'first', 'Bình Trần');
  const onlyB = await createApplicant(request, 'second', 'Chi Lê');
  const coOrg = await createApplicant(request, 'coorg', 'Dung Võ');
  const params = { event_a: eventA, event_b: eventB };
  for (const eventId of [eventA, eventB]) {
    const assignment = await request.post(`/api/v1/admin/events/${eventId}/staff`, {
      headers: admin.headers,
      data: { user_id: coOrg.session.userId, staff_role: 'co_organizer' },
    });
    expect(assignment.status()).toBe(201);
  }
  const denied = await request.get(overlapPath, { headers: coOrg.session.headers, params });
  expect(denied.status()).toBe(403);
  const staffPage = await browser.newPage();
  try {
    await loginViaUi(staffPage, coOrg.email, coOrg.password);
    await staffPage.goto('/admin/analytics/compare');
    await expect(staffPage.getByText('Access denied', { exact: true })).toBeVisible();
    await expect(staffPage.getByRole('button', { name: 'Choose event A' })).toHaveCount(0);
  } finally {
    await staffPage.close();
  }

  const sharedAtA = await register(request, admin, shared.session, eventA);
  const sharedAtB = await register(request, admin, shared.session, eventB);
  const firstAtA = await register(request, admin, onlyA.session, eventA);
  await register(request, admin, onlyA.session, eventB); // Registered at B without a check-in.
  const secondAtB = await register(request, admin, onlyB.session, eventB);
  await sharedAtA();
  await firstAtA();

  await attachCspAndErrorGuards(page);
  await loginViaUi(page, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
  await page.goto('/admin/analytics');
  await page.getByRole('link', { name: 'Compare events' }).click();
  await expect(page).toHaveURL(/\/admin\/analytics\/compare$/);
  const basis = page.getByRole('combobox', { name: 'Compare by' });
  await expect(basis).toHaveValue('checked_in');
  await selectEvents(page, titleA, titleB);
  await expect(page.getByText(/No attendee check-ins recorded/)).toBeVisible();
  await expect(page.getByText('No attendees in this group.')).toBeVisible();
  await expect(page.getByText(/Results may change/)).toHaveCount(2);

  await sharedAtB();
  await secondAtB();
  await page.getByRole('button', { name: 'Refresh', exact: true }).click();
  const list = page.getByRole('list', { name: 'Attendees' });
  const profiles = list.getByRole('link');
  await expect(profiles).toHaveText([shared.name]);
  await expect(page.getByText(/No attendee check-ins recorded/)).toHaveCount(0);
  await expect(list.getByText('s***@example.test', { exact: true })).toBeVisible();
  await expect(list).not.toContainText(shared.email);
  const sharedProfile = list.getByRole('link', { name: shared.name });
  await expect(sharedProfile).toHaveAttribute('href', `/admin/users/${shared.session.userId}`);
  await expect(page.getByRole('tab', { name: 'Both events 1' })).toHaveAttribute('aria-selected', 'true');
  await page.getByRole('tab', { name: 'Only A 1' }).click();
  await expect(profiles).toHaveText([onlyA.name]);
  await page.getByRole('tab', { name: 'Only B 1' }).click();
  await expect(profiles).toHaveText([onlyB.name]);
  await assertNoHorizontalOverflow(page, 'desktop event comparison');

  await page.setViewportSize({ width: 375, height: 812 });
  await page.getByRole('button', { name: 'Swap events' }).click();
  await expect(profiles).toHaveText([onlyA.name]);
  await basis.selectOption('registered');
  await expect(page.getByRole('tab', { name: 'Only B 0' })).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByText('No attendees in this group.')).toBeVisible();
  await page.getByRole('tab', { name: 'Both events 2' }).click();
  await expect(profiles).toHaveText([shared.name, onlyA.name]);
  await assertNoHorizontalOverflow(page, 'mobile event comparison');
  await assertCleanPage(page);

  // Exercise real pagination with two shared registrations instead of provisioning 21 accounts.
  for (const [index, attendee] of [shared, onlyA].entries()) {
    const result = await request.get(overlapPath, {
      headers: admin.headers,
      params: { ...params, basis: 'registered', page_size: 1, page: index + 1 },
    });
    expect(result.status()).toBe(200);
    expect(result.headers()['cache-control']).toBe('no-store');
    expect(await result.json()).toMatchObject({
      summary: { both: 2, a_only: 0, b_only: 1, a_total: 2, b_total: 3 },
      meta: { page: index + 1, page_size: 1, total_items: 2, total_pages: 2 },
      data: [{ id: attendee.session.userId, name: attendee.name }],
    });
  }
  await sharedProfile.click();
  await expect(page).toHaveURL(`/admin/users/${shared.session.userId}`);
  await expect(page.getByRole('region', { name: 'Registration history' })).toBeVisible();
});

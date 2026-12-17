import { expect, test, type Page } from '@playwright/test';
import type { AgendaItemView } from '../src/types/api';
import { assertCleanPage, assertNoHorizontalOverflow, attachCspAndErrorGuards, fillDateTime } from './helpers';

const origin = 'http://127.0.0.1:5150';
const eventId = 'cloud-day';
const eventTitle = 'Cloud Day: Designing Resilient Serverless Applications in Central Vietnam';
const start = new Date(Date.now() + 14 * 86_400_000).toISOString();
const end = new Date(Date.now() + 14 * 86_400_000 + 7_200_000).toISOString();
const now = new Date().toISOString();
const event = {
  id: eventId, title: eventTitle, description: Array.from({ length: 24 }, (_, index) =>
    'Workshop topic ' + (index + 1) + ' covers serverless design and real-world lessons.').join('\n\n'),
  status: 'published', starts_at: start, ends_at: end, timezone: 'Asia/Ho_Chi_Minh',
  location: { type: 'online', venue_name: null, venue_address: null, online_url: null },
  capacity: 45, registered_count: 0, seats_remaining: 45, pending_application_count: 12,
  registration_window: { is_open: true, opens_at: null, closes_at: null },
  speaker_application_window: { is_open: false, enabled: false, closes_at: null },
  approved_speaker_count: 0, banner: null, banner_version: '0', topic_tags: ['serverless'],
  series: null, published_at: now, created_at: now, updated_at: now,
  intake_questions: [], viewer: { can_register_as_attendee: true, can_manage: true, participation: null },
};
const other = { ...event, id: 'community-day', title: 'Community Day', pending_application_count: 0 };
const user = {
  id: 'mock-user', name: 'Sample Organizer', email: 'organizer@example.test',
  role: 'admin', status: 'active', email_verified: true, has_password: true,
  verification: { status: 'verified', method: 'email_link', verified_at: now },
  email_ownership: { status: 'proven', verified_at: now },
  technical_interests: ['serverless'], personalization_enabled: true,
  profile: { complete: true, missing_fields: [] },
};
const applicant = {
  id: 'mock-applicant', name: 'Sample Applicant', email: 'applicant@example.test', status: 'active',
  occupation_status: 'working', cloud_experience_band: '1_3',
};
const registration = {
  id: 'registration-1', event, applicant, status: 'pending', effective_status: 'pending',
  applied_at: now, pending_age_seconds: 172900, has_checked_in: false,
  application: { reason: 'I would like to practice reviewing a resilient serverless architecture.' },
  review: { can_approve: true, can_reject: true, can_revoke: false },
};
const nextRegistration = {
  ...registration, id: 'registration-2',
  applicant: { ...applicant, id: 'next-applicant', name: 'Next Applicant' },
};
const meta = (page = 1, total = 1, pages = 1) => ({
  page, page_size: 20, total_items: total, total_pages: pages,
});
const summary = { pending: 12, registered: 0, checked_in: 0, rejected: 0, cancelled: 0, capacity: 45, seats_remaining: 45 };
const queueQuery = 'event_id=cloud-day&status=pending&stale_hours=48&q=sample&sort=applied_at&occupation_status=working&cloud_experience_band=1_3&has_links=true&page=2';
type MockRequest = { path: string; query: URLSearchParams; method: string; payload: unknown };

async function mockApi(page: Page, role: 'admin' | 'user' | 'guest' = 'admin') {
  const requests: MockRequest[] = [];
  let approved = false;
  let failDetail = false;
  let createdDraft = false;
  await attachCspAndErrorGuards(page);
  await page.context().route('**/*', async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    if (url.origin !== origin) return route.abort('blockedbyclient');
    const path = url.pathname;
    if (!path.startsWith('/api/')) return route.continue();
    const method = request.method();
    const query = url.searchParams;
    const payload: unknown = request.postData() ? request.postDataJSON() : null;
    requests.push({ path, query, method, payload });
    const json = (body: unknown, status = 200) => route.fulfill({ json: body, status });
    const list = (data: unknown[]) => json({ data, meta: meta(1, data.length) });

    if (path === '/api/v1/auth/bootstrap') return json({
      authenticated: role !== 'guest', user: role === 'guest' ? null : { ...user, role },
      csrf_token: 'mock-csrf', csrf_scope: role === 'guest' ? 'pre_auth' : 'session',
    });
    if (path === '/api/v1/me') return json({ ...user, role });
    if (path === '/api/v1/auth/csrf') return json({ csrf_token: 'mock-csrf' });
    if (path === '/api/v1/admin/events' && method === 'POST') {
      createdDraft = true;
      return json({ ...event, status: 'draft' }, 201);
    }
    if (path === '/api/v1/admin/events') return list([event, other]);
    if (path === '/api/v1/events') return list([event]);
    if (path === '/api/v1/events/recommendations') return json({
      mode: 'personalized', personalization_enabled: true, has_profile_interests: true,
      data: [{ ...event, reasons: [{ kind: 'profile_interest', label: 'Matches your interest: serverless' }] }],
    });
    if (path === '/api/v1/events/' + eventId) return json(event);
    if (path === '/api/v1/admin/events/' + eventId) return json(createdDraft ? { ...event, status: 'draft' } : event);
    if (path === '/api/v1/admin/events/' + other.id) return json(other);
    if (path === '/api/v1/admin/registrations') {
      const rows = query.get('event_id') === other.id ? [] : approved ? [nextRegistration] : [registration, nextRegistration];
      return json({ data: rows, meta: meta(Number(query.get('page') || 1), 22, 2) });
    }
    if (path === '/api/v1/admin/registrations/' + registration.id) {
      return failDetail ? json({ error: 'not_found' }, 404) : json(approved ? { ...registration, status: 'registered' } : registration);
    }
    if (path === '/api/v1/admin/registrations/' + nextRegistration.id) return json(nextRegistration);
    if (path === '/api/v1/admin/registrations/' + registration.id + '/approve') {
      if (!(payload as { confirm_over_limit?: boolean } | null)?.confirm_over_limit) {
        return json({ error: 'confirmation_required' }, 409);
      }
      approved = true;
      return json({ ...registration, status: 'registered', effective_status: 'registered' });
    }
    if (path === '/api/v1/admin/events/' + eventId + '/registrations') {
      const confirmed = query.get('reconfirmation_status') === 'confirmed';
      const data = confirmed ? [{
        id: registration.id, attendee: applicant, status: 'registered',
        reconfirmation_status: 'confirmed', applied_at: now,
      }] : [];
      return json({ data, summary, meta: { ...meta(1, confirmed ? 27 : 0, confirmed ? 3 : 1), page_size: 10 } });
    }
    if (path === '/api/v1/admin/events/' + eventId + '/registrations.csv') return route.fulfill({
      contentType: 'text/csv; charset=utf-8',
      headers: { 'Content-Disposition': `attachment; filename="event-${eventId}-registrations.csv"` },
      body: 'name,status\nSample,registered\n',
    });
    if (path.endsWith('/notification-summary')) return json({
      event_id: eventId, total: 5, sent: 4, failed: 1, skipped: 0, pending: 0, sending: 0, outbox_status: 'completed',
    });
    if (path.endsWith('.csv')) return route.fulfill({ contentType: 'text/csv', body: 'name,status\nSample,registered\n' });
    if (path === '/api/v1/admin/referral-codes') return list([{
      id: 'code-1', code: 'cloud-day', label: 'Community', is_active: true, event_id: null,
      partner_category: 'ambassador', applications_count: 0, confirmed_count: 0, checked_in_count: 0,
    }]);
    if (path === '/api/v1/events/' + eventId + '/registrations' && method === 'POST') return json({
      id: 'new-application', status: 'pending', event_id: eventId, applied_at: now,
    }, 201);
    if (method !== 'GET') return json({ error: 'unmocked_mutation' }, 501);
    return list([]);
  });
  return { requests, setDetailError: (value: boolean) => { failDetail = value; } };
}

async function cleanLayout(page: Page) {
  await assertNoHorizontalOverflow(page);
  await assertCleanPage(page);
}

async function analytics(page: Page) {
  const { requests } = await mockApi(page);
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  await page.goto('/admin/analytics');
  const heading = page.getByRole('heading', { name: 'Longitudinal analytics' });
  const impact = page.getByRole('link', { name: 'Public impact page' });
  const share = page.getByRole('button', { name: 'Share links & codes' });
  const exportCsv = page.getByRole('button', { name: 'Export overview CSV' });
  await expect(heading).toBeVisible();
  await expect(impact).toHaveAttribute('href', '/impact');
  await impact.focus();
  await page.keyboard.press('Tab');
  await expect(share).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(exportCsv).toBeFocused();
  const buttons = await Promise.all([impact.boundingBox(), share.boundingBox(), exportCsv.boundingBox()]);
  const headingBox = (await heading.boundingBox())!;
  expect(buttons.every((box) => box && box.height === buttons[0]?.height && box.y >= headingBox.y + headingBox.height)).toBe(true);
  await exportCsv.click();
  await expect.poll(() => requests.some((item) => item.path.endsWith('overview.csv'))).toBe(true);
  await share.click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: 'Share link & UTM builder' })).toBeVisible();
  const landing = dialog.getByLabel('Landing page');
  if (await landing.count()) {
    await landing.selectOption(eventId);
    await expect(dialog.getByText(eventTitle + ' · /events/' + eventId)).toBeVisible();
  }
  await dialog.getByLabel('utm_source').fill('Đà Nẵng & cloud');
  const output = dialog.getByRole('textbox', { name: 'Generated shareable URL' });
  const link = new URL((await output.textContent())!);
  expect(link.searchParams.get('utm_source')).toBe('nngcloud');
  const copy = dialog.getByRole('button', { name: 'Copy share link' });
  await copy.click();
  await expect(copy).toBeFocused();
  await expect(dialog.getByText('Share link copied')).toBeVisible();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(link.href);
  await cleanLayout(page);
  await page.keyboard.press('Escape');
  await expect(dialog).not.toBeVisible();
  await expect(share).toBeFocused();
}

test.use({ serviceWorkers: 'block' });

for (const viewport of [{ width: 390, height: 844 }, { width: 1280, height: 800 }]) {
  test.describe(String(viewport.width), () => {
    test.use({ viewport });

    test('01–02 restore the queue and review before any decision', async ({ page }) => {
      const { requests, setDetailError } = await mockApi(page);
      await page.goto('/admin/registrations?' + queueQuery);
      const review = page.getByRole('button', { name: 'Review application from Sample Applicant' });
      await expect(review).toBeVisible();
      await expect(page.getByRole('checkbox', { name: 'Select application from Sample Applicant' })).not.toBeChecked();
      if (viewport.width > 768) {
        const row = page.getByRole('row').filter({ has: review });
        await row.press('Enter');
        await expect(row).toHaveAttribute('data-state', 'selected');
        await page.keyboard.press('a');
      } else await review.click();
      const back = page.getByRole('link', { name: 'Back to queue' });
      await expect(back).toBeVisible();
      expect(new URL(page.url()).search).toBe('');
      expect(requests.filter((item) => item.method === 'POST')).toEqual([]);
      await back.click();
      await expect(review).toBeFocused();
      expect(Object.fromEntries(new URL(page.url()).searchParams)).toEqual(Object.fromEntries(new URLSearchParams(queueQuery)));
      expect(requests.filter((item) => item.path === '/api/v1/admin/registrations').at(-1)?.query.get('event_id')).toBe(eventId);
      if (viewport.width > 768) await page.keyboard.press('Enter');
      else await review.click();
      await expect(back).toBeVisible();
      await page.goBack();
      await expect(review).toBeFocused();
      await review.click();
      await back.click();
      const nextReview = page.getByRole('button', { name: 'Review application from Next Applicant' });
      await nextReview.click();
      await expect(page.getByRole('complementary', { name: 'Applicant Next Applicant', exact: true })).toBeVisible();
      await page.goBack();
      await expect(nextReview).toBeFocused();
      setDetailError(true);
      await review.click();
      await expect(page.getByText('Could not load registration details')).toBeVisible();
      await back.click();
      await expect(review).toBeFocused();
      setDetailError(false);
      await review.click();
      const approve = page.getByRole('button', { name: 'Approve application' });
      await approve.click();
      await page.getByRole('button', { name: 'Cancel', exact: true }).click();
      expect(requests.filter((item) => item.method === 'POST')).toHaveLength(1);
      await approve.click();
      await page.getByRole('button', { name: 'Confirm approval' }).click();
      await expect(page.getByText(/Attendance application approved/)).toBeVisible();
      await back.click();
      await expect(page.getByRole('button', { name: 'Review application from Next Applicant' })).toBeFocused();
      await cleanLayout(page);
      await page.goto('/admin/registrations/registration-1');
      await expect(back).toHaveAttribute('href', '/admin/registrations');
    });

    test('03–05 reach pending work, isolate risky actions, and confirm filtered CSV', async ({ page }) => {
      const { requests } = await mockApi(page);
      await page.goto('/admin/events');
      const pending = page.getByRole('link', { name: '12 attendee applications pending' });
      await expect(pending).toBeVisible();
      if (viewport.width === 1280) {
        await expect(page.getByText('Approved 0/45', { exact: true }).first()).toBeVisible();
      }
      await cleanLayout(page);
      await pending.click();
      await expect(page).toHaveURL(/event_id=cloud-day&status=pending/);
      await page.goBack();
      if (viewport.width < 768) await page.getByText('Details and actions').first().click();
      const more = page.getByRole('button', { name: 'More actions for ' + eventTitle });
      await more.click();
      await expect(page.getByRole('menuitem', { name: 'Duplicate' })).toBeInViewport();
      await expect(page.getByRole('menuitem', { name: 'Remove' })).toBeInViewport();
      await page.getByRole('menuitem', { name: 'Remove' }).click();
      const dialog = page.getByRole('dialog');
      await expect(dialog.getByRole('button', { name: 'Keep event' })).toBeFocused();
      await page.keyboard.press('Escape');
      await expect(dialog).not.toBeVisible();
      await expect(more).toBeFocused();
      expect(requests.filter((item) => item.method !== 'GET')).toEqual([]);
      await page.getByRole('link', { name: 'Details for ' + eventTitle }).click();
      await expect(page.getByRole('link', { name: 'Review applications' })).toBeVisible();
      await expect(page.getByText('No approved attendees yet')).toBeVisible();
      await expect(page.getByRole('link', { name: 'Review 12 applications' })).toBeVisible();
      await expect(page.getByRole('button', { name: 'Remove event' })).not.toBeVisible();
      await page.getByText('Danger zone').click();
      await expect(page.getByRole('button', { name: 'Remove event' })).toBeVisible();
      const rosterRequests = () => requests.filter((item) => item.path === '/api/v1/admin/events/' + eventId + '/registrations');
      await page.getByLabel('Status', { exact: true }).selectOption('pending');
      await expect.poll(() => rosterRequests().at(-1)?.query.get('status')).toBe('pending');
      await page.getByLabel('Reconfirmation', { exact: true }).selectOption('confirmed');
      await expect.poll(() => rosterRequests().at(-1)?.query.get('reconfirmation_status')).toBe('confirmed');
      const csvRequests = () => requests.filter((item) => item.path === '/api/v1/admin/events/' + eventId + '/registrations.csv');
      const exportButton = page.getByRole('button', { name: 'Export filtered CSV (27)' });
      const exportDialog = page.getByRole('dialog', { name: 'Export filtered registrations' });
      await exportButton.click();
      await expect(exportDialog).toContainText('Download 27 matching registrations across all pages.');
      await expect(exportDialog.getByText('Approved', { exact: true })).toBeVisible();
      await expect(exportDialog.getByText('Seat confirmed', { exact: true })).toBeVisible();
      await expect(exportDialog.getByRole('button', { name: 'Cancel' })).toBeFocused();
      expect(csvRequests()).toHaveLength(0);
      await page.keyboard.press('Escape');
      await expect(exportDialog).not.toBeVisible();
      await expect(exportButton).toBeFocused();
      expect(csvRequests()).toHaveLength(0);
      await exportButton.click();
      const download = page.waitForEvent('download');
      await exportDialog.getByRole('button', { name: 'Download CSV' }).click();
      expect((await download).suggestedFilename()).toBe(`event-${eventId}-registrations.csv`);
      expect(csvRequests().map((item) => Object.fromEntries(item.query))).toEqual([{
        status: 'registered', reconfirmation_status: 'confirmed', sort: '-applied_at', expected_count: '27',
      }]);
      await cleanLayout(page);
    });

    test('06–07 fit the analytics toolbar and share builder', async ({ page }) => analytics(page));

    test('08 display draft defaults in the collapsed registration window', async ({ page }) => {
      const { requests } = await mockApi(page);
      await page.goto('/admin/events/new');
      await expect(page).toHaveTitle(/^Create event draft/);
      await expect(page.getByRole('heading', { name: 'Create event draft' })).toBeVisible();
      const summary = page.locator('summary').filter({ hasText: 'Registration window' });
      await expect(summary).toContainText('Opens on publication · Closes at event start');
      await summary.click();
      const registrationOpens = page.getByLabel('Registration opens (optional)');
      await expect(registrationOpens).toBeVisible();
      if (viewport.width === 1280) {
        const draftStart = new Date(Date.parse(start));
        const draftEnd = new Date(Date.parse(end));
        const opens = new Date(draftStart.getTime() - 86_400_000);
        const closes = new Date(draftStart.getTime() - 3_600_000);
        for (const date of [draftStart, draftEnd, opens, closes]) date.setUTCSeconds(0, 0);
        await fillDateTime(page, 'ev-reg-open', opens);
        await fillDateTime(page, 'ev-reg-close', closes);
        await summary.click();
        await expect(summary).toContainText(/Opens .+ \(GMT\+7\) · Closes .+ \(GMT\+7\)/);
        await page.getByLabel(/Event name/).fill('Example draft only');
        await page.locator('textarea#ev-description').fill('An example draft for the local test.');
        await fillDateTime(page, 'ev-starts-at', draftStart);
        await fillDateTime(page, 'ev-ends-at', draftEnd);
        await page.getByRole('combobox', { name: 'Format' }).selectOption('online');
        await page.getByLabel(/Online attendance link/).fill('https://example.test/local-event');
        await page.getByRole('button', { name: 'Create event draft' }).click();
        await expect(page).toHaveURL('/admin/events/' + eventId);
        expect(requests.filter((item) => item.method === 'POST').map((item) => item.path)).toEqual(['/api/v1/admin/events']);
        expect(requests.find((item) => item.method === 'POST')?.payload).toMatchObject({
          registration_opens_at: opens.toISOString(),
          registration_closes_at: closes.toISOString(),
        });
      } else {
        await summary.click();
        await expect(registrationOpens).not.toBeVisible();
      }
      await cleanLayout(page);
    });

    test('09 show one Discovery list across list, calendar, and filters', async ({ page }) => {
      await mockApi(page, 'user');
      await page.goto('/events');
      await expect(page.locator('a[href="/events/' + eventId + '"]')).toHaveCount(1);
      await expect(page.getByText('Matches your interest: serverless')).toBeVisible();
      await expect(page.getByText('Attendee applications open')).toBeVisible();
      const cfp = page.getByRole('checkbox', { name: 'CFP open' });
      await cfp.click();
      await expect(cfp).toBeChecked();
      await expect(page.getByRole('heading', { name: 'No matching events' })).toBeVisible();
      await expect(page.getByText('0 events loaded')).toBeVisible();
      await expect(page.getByText('Matches your interest: serverless')).toHaveCount(0);
      await cfp.click();
      await expect(cfp).not.toBeChecked();
      await page.getByRole('group', { name: 'View mode' }).getByRole('button', { name: /calendar/i }).click();
      await expect(page).toHaveURL(/view=calendar/);
      await expect(page.getByText('Matches your interest: serverless')).toHaveCount(0);
      await page.goBack();
      await expect(page.locator('a[href="/events/' + eventId + '"]')).toHaveCount(1);
      await cleanLayout(page);
    });

    test('10 use the same application action in the sidebar and mobile bar', async ({ page }) => {
      const { requests } = await mockApi(page, 'user');
      // The agenda follows the sidebar on mobile. Give the workshop enough scheduled
      // content for the sidebar action to scroll out of view before reaching the footer.
      const slotDurationMs = 15 * 60_000;
      const agenda: AgendaItemView[] = [
        'Welcome and workshop goals',
        'Designing event-driven workflows',
        'Routing events with EventBridge',
        'Queue-backed processing with SQS',
        'Stretch break',
        'Handling retries and dead-letter queues',
        'Tracing a failed request',
        'Architecture Q&A and wrap-up',
      ].map((title, index) => {
        const startsAt = Date.parse(event.starts_at) + index * slotDurationMs;
        return {
          id: `00000000-0000-4000-8000-00000000000${index + 1}`,
          starts_at: new Date(startsAt).toISOString(),
          ends_at: new Date(startsAt + slotDurationMs).toISOString(),
          title,
          description: null,
          speaker_name: null,
          room: null,
          display_order: index,
        };
      });
      await page.route(`${origin}/api/v1/events/${eventId}/agenda`, (route) => (
        route.request().method() === 'GET' ? route.fulfill({ json: { data: agenda } }) : route.fallback()
      ));
      await page.goto('/events/' + eventId);
      await expect(page.locator('[data-slot="agenda-row"]')).toHaveCount(agenda.length);
      const sticky = page.locator('[data-slot="sticky-register-bar"]');
      const sidebarApply = page.locator('button').filter({ hasText: /^Apply to attend$/ }).and(page.locator(':not([data-slot="sticky-register-bar"] *)'));
      await expect(sidebarApply).toBeAttached();
      if (viewport.width < 768) {
        const stickyApply = sticky.getByRole('button', { name: 'Apply to attend' });
        await sidebarApply.scrollIntoViewIfNeeded();
        await expect(sidebarApply).toBeInViewport();
        await expect(stickyApply).toHaveCount(0);
        await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
        await expect(sidebarApply).not.toBeInViewport();
        await expect(stickyApply).toBeInViewport();
        await sidebarApply.scrollIntoViewIfNeeded();
        await expect(sidebarApply).toBeInViewport();
        await expect(stickyApply).toHaveCount(0);
        await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
        await expect(stickyApply).toBeInViewport();

        const footer = page.getByRole('contentinfo');
        for (const name of ['Community Impact', 'Privacy Policy', 'Terms of Service']) {
          const link = footer.getByRole('link', { name, exact: true });
          await expect(link).toBeInViewport({ ratio: 1 });
          await expect.poll(async () => {
            const linkBottom = await link.evaluate((element) => element.getBoundingClientRect().bottom);
            const barTop = await sticky.evaluate((element) => element.getBoundingClientRect().top);
            return linkBottom <= barTop;
          }).toBe(true);
          await link.click({ trial: true });
        }
        await stickyApply.click();
      } else {
        await expect(sticky).not.toBeVisible();
        await sidebarApply.click();
      }
      const dialog = page.getByRole('dialog');
      await expect(dialog).toBeVisible();
      const opener = viewport.width < 768 ? sticky.getByRole('button', { name: 'Apply to attend' }) : sidebarApply;
      await page.keyboard.press('Escape');
      await expect(dialog).not.toBeVisible();
      await expect(opener).toBeFocused();
      await opener.click();
      await dialog.getByLabel(/Reason for attending/).fill('I would like to learn more about event-driven workloads.');
      await dialog.getByRole('button', { name: /submit/i }).click();
      await expect.poll(() => requests.filter((item) => item.method === 'POST').length).toBe(1);
      await cleanLayout(page);
    });

    test('11–12 scope publish logs and expand the empty speaker queue', async ({ page }) => {
      const { requests } = await mockApi(page);
      await page.goto('/admin/events/' + eventId + '?tab=notifications');
      const log = page.getByRole('link', { name: 'View email log details' });
      await log.focus();
      await page.keyboard.press('Tab');
      await expect(page.getByRole('button', { name: 'Send email manually' })).toBeFocused();
      await expect(log).toHaveAttribute('href', '/admin/notifications?event_id=cloud-day&notification_type=event_published');
      await log.click();
      const type = page.getByLabel('Filter by notification type');
      await expect(type).toHaveValue('event_published');
      await expect.poll(() => requests.filter((item) => item.path.endsWith('/email-notifications')).at(-1)?.query.get('event_id')).toBe(eventId);
      expect(requests.filter((item) => item.path.endsWith('/email-notifications')).at(-1)?.query.get('notification_type')).toBe('event_published');
      await type.selectOption('');
      await expect.poll(() => requests.filter((item) => item.path.endsWith('/email-notifications')).at(-1)?.query.has('notification_type')).toBe(false);
      expect(requests.filter((item) => item.path.endsWith('/email-notifications')).at(-1)?.query.get('event_id')).toBe(eventId);
      await page.goto('/admin/review?event_id=' + eventId + '&q=cloud&sort=-submitted_at&page=2');
      await expect(page.getByText('Selected event', { exact: true })).toBeVisible();
      await page.getByRole('button', { name: 'Show all statuses' }).click();
      await expect(page.getByRole('combobox', { name: 'Status', exact: true })).toHaveValue('all');
      await expect(page.getByRole('button', { name: 'Clear event filter' })).toBeVisible();
      await expect(page.getByRole('button', { name: 'Show all statuses' })).not.toBeVisible();
      expect(Object.fromEntries(new URL(page.url()).searchParams)).toEqual({
        event_id: eventId, q: 'cloud', sort: '-submitted_at', page: '1', status: 'all',
      });
      await expect.poll(() => {
        const query = requests.filter((item) => item.path.endsWith('/speaker-submissions')).at(-1)?.query;
        return query && { event: query.get('event_id'), q: query.get('q'), sort: query.get('sort'), page: query.get('page') };
      }).toEqual({ event: eventId, q: 'cloud', sort: '-submitted_at', page: '1' });
      expect(requests.filter((item) => item.method !== 'GET')).toEqual([]);
      await cleanLayout(page);
    });
  });
}

for (const width of [375, 735, 768, 1440]) {
  test.describe(String(width), () => {
    test.use({ viewport: { width, height: 844 } });
    test('06–07 preserve toolbar focus and readable share links', async ({ page }) => analytics(page));
  });
}

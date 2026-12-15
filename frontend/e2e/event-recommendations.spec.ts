import { expect, test, type Page } from '@playwright/test';
import type { EventRecommendationsResponse } from '../src/types/api';
import {
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  BASE_URL,
  apiLogin,
  apiRegisterAndVerify,
  assertCleanPage,
  assertNoHorizontalOverflow,
  attachCspAndErrorGuards,
  loginViaUi,
  uniqueEmail,
} from './helpers';

async function openRecommendationsPage(page: Page, path: '/' | '/events'): Promise<EventRecommendationsResponse> {
  const recommendations = page.waitForResponse((res) =>
    new URL(res.url()).pathname === '/api/v1/events/recommendations' && res.request().method() === 'GET',
  );
  await page.goto(path);
  const response = await recommendations;
  expect(response.status()).toBe(200);
  expect(response.headers()['cache-control']).toContain('private');
  expect(response.headers()['cache-control']).toContain('no-store');
  expect((response.headers()['vary'] ?? '').toLowerCase()).toContain('cookie');
  return response.json();
}

test.describe('Personalized Event Recommendations (P4-F06)', () => {
  test('surfaces cold-start prompt, interest match reasons, home shelf, and opt-out controls under strict CSP', async ({
    browser,
    request,
  }) => {
    const adminSession = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);

    // Publish an upcoming event tagged `serverless` so personalized signal S3 matches cleanly.
    const startsAt = new Date(Date.now() + 4 * 24 * 60 * 60_000);
    const endsAt = new Date(startsAt.getTime() + 2 * 60 * 60_000);
    const taggedTitle = `E2E Serverless Summit ${Date.now()}`;
    const createRes = await request.post(`${BASE_URL}/api/v1/admin/events`, {
      headers: adminSession.headers,
      data: {
        title: taggedTitle,
        description: 'Automated E2E recommendation signal verification event.',
        starts_at: startsAt.toISOString(),
        ends_at: endsAt.toISOString(),
        timezone: 'Asia/Ho_Chi_Minh',
        location: {
          type: 'in_person',
          venue_name: 'FCAJ E2E Auditorium',
          venue_address: 'Da Nang',
          online_url: null,
        },
        capacity: 50,
        registration_closes_at: null,
        speaker_applications_enabled: false,
        speaker_application_closes_at: null,
        speaker_materials_closes_at: null,
        max_speakers: null,
        topic_tags: ['serverless'],
      },
    });
    expect(createRes.ok(), `Create event failed: ${createRes.status()}`).toBeTruthy();
    const created = (await createRes.json()) as { id: string };
    const pubRes = await request.post(`${BASE_URL}/api/v1/admin/events/${created.id}/publish`, {
      headers: adminSession.headers,
    });
    expect(pubRes.ok(), `Publish event failed: ${pubRes.status()}`).toBeTruthy();

    // Verify guest privacy headers & fallback render.
    const guestCtx = await browser.newContext();
    const guestPage = await guestCtx.newPage();
    await attachCspAndErrorGuards(guestPage);
    await openRecommendationsPage(guestPage, '/events');
    await expect(guestPage.locator(`a[href="/events/${created.id}"]`)).toHaveCount(1);
    await assertCleanPage(guestPage, 'guest /events recommendations');
    await guestCtx.close();

    // Verify cold-start -> set profile interest -> personalized -> opt-out flow as fresh member.
    const memberEmail = uniqueEmail('e2e-rec-member');
    const member = await apiRegisterAndVerify(request, {
      email: memberEmail,
      name: 'Recommendation Member',
    });

    const memberCtx = await browser.newContext();
    const page = await memberCtx.newPage();
    await attachCspAndErrorGuards(page);
    await loginViaUi(page, member.email, member.password);

    const coldStart = await openRecommendationsPage(page, '/events');
    expect(coldStart.has_profile_interests).toBe(false);
    const eventLink = page.locator(`a[href="/events/${created.id}"]`);
    const eventRow = page.getByRole('listitem').filter({ has: eventLink });
    await expect(eventLink).toHaveCount(1);
    const promptLink = page.getByRole('link', { name: 'Set interests in Profile' });
    await expect(promptLink).toHaveAttribute('href', '/me/profile#technical-interests');
    await promptLink.click();

    await expect(page).toHaveURL(/\/me\/profile#technical-interests$/);
    const tagInput = page.locator('#profile-technical-interests');
    await expect(tagInput).toBeVisible();
    await tagInput.fill('serverless');
    await tagInput.press('Enter');
    await page.getByRole('button', { name: 'Save technical interests' }).click();
    await expect(page.getByText('Technical interests updated.')).toBeVisible();

    const personalized = await openRecommendationsPage(page, '/events');
    expect(personalized.mode).toBe('personalized');
    await expect(eventLink).toHaveCount(1);
    await expect(eventRow.getByText(taggedTitle, { exact: true })).toBeVisible();
    await expect(eventRow.getByText('Matches your interest: serverless', { exact: true })).toBeVisible();
    await assertCleanPage(page, 'member /events personalized');
    await assertNoHorizontalOverflow(page, 'member /events desktop');

    // Home shelf displays personalized picks.
    const homePersonalized = await openRecommendationsPage(page, '/');
    expect(homePersonalized.mode).toBe('personalized');
    const homeShelf = page.locator('[data-slot="home-recommended-events"]');
    await expect(homeShelf).toBeVisible();
    await expect(homeShelf.getByRole('heading', { name: 'Recommended for you' })).toBeVisible();
    await assertCleanPage(page, 'member / home personalized shelf');

    // Opt out via Profile toggle -> chronological mode on /events and no personalized shelf on /.
    await page.goto('/me/profile#personalization');
    const toggle = page.locator('[data-slot="personalization-toggle"]');
    await expect(toggle).toHaveAttribute('aria-pressed', 'true');
    await toggle.click();
    await expect(toggle).toHaveAttribute('aria-pressed', 'false');
    await expect(page.getByText(/Personalized event recommendations turned off/i)).toBeVisible();
    await assertCleanPage(page, '/me/profile personalization toggle');

    const optedOut = await openRecommendationsPage(page, '/events');
    expect(optedOut.mode).toBe('opted_out');
    await expect(eventLink).toHaveCount(1);
    await expect(eventRow.getByText(taggedTitle, { exact: true })).toBeVisible();
    await expect(page.locator('[data-slot="recommendation-reason-chip"]')).toHaveCount(0);
    await assertCleanPage(page, 'member /events opted_out');

    const homeOptedOut = await openRecommendationsPage(page, '/');
    expect(homeOptedOut.mode).toBe('opted_out');
    await expect(homeShelf).toHaveCount(0);

    await memberCtx.close();
  });
});

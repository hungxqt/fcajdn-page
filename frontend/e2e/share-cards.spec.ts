import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import {
  apiLogin,
  apiRegisterAndVerify,
  assertCleanPage,
  assertNoHorizontalOverflow,
  attachCspAndErrorGuards,
  loginViaUi,
  uniqueEmail,
} from './helpers';

const E2E_EVENT_ID = '11111111-1111-4111-8111-111111111111';
const E2E_ATT_PART_ID = '22222222-2222-4222-8222-222222222222';
const E2E_SPK_PART_ID = '33333333-3333-4333-8333-333333333333';
const E2E_SPK_SUB_ID = '44444444-4444-4444-8444-444444444444';

function buildShareCardFixtures(userId: string, userName: string) {
  const startsAt = '2026-10-15T01:30:00Z';
  const endsAt = '2026-10-15T05:00:00Z';
  const issuedAt = '2026-10-15T06:00:00Z';

  const attendanceCert = {
    id: 'cert-att-e2e-1',
    participation_id: E2E_ATT_PART_ID,
    certificate_code: 'FCAJ-7K9M-2P4Q-8R3T-5VWX',
    role_kind: 'attendee' as const,
    recipient_name: userName,
    event_id: E2E_EVENT_ID,
    event_title: 'Hội thảo Kiến trúc Đám mây & AI Đà Nẵng 2026',
    event_starts_at: startsAt,
    event_ends_at: endsAt,
    event_timezone: 'Asia/Ho_Chi_Minh',
    topic_title: null,
    issued_at: issuedAt,
  };

  const speakerCert = {
    id: 'cert-spk-e2e-1',
    participation_id: E2E_SPK_PART_ID,
    certificate_code: 'FCAJ-SPK1-9988-7766-5544',
    role_kind: 'speaker' as const,
    recipient_name: userName,
    event_id: E2E_EVENT_ID,
    event_title: 'Hội thảo Kiến trúc Đám mây & AI Đà Nẵng 2026',
    event_starts_at: startsAt,
    event_ends_at: endsAt,
    event_timezone: 'Asia/Ho_Chi_Minh',
    topic_title: 'Scaling Rust Microservices with EventBridge',
    issued_at: issuedAt,
  };

  const recapSummary = {
    role_summary: 'Speaker & Attendee',
    checked_in: true,
    checked_in_at: startsAt,
    feedback_submitted: true,
    certificate_code: speakerCert.certificate_code,
    questions_asked_count: 3,
    talks: [
      {
        id: E2E_SPK_SUB_ID,
        topic_title: 'Scaling Rust Microservices with EventBridge',
        role: 'speaker',
      },
    ],
    badges_earned: [
      { slug: 'first-check-in', name: 'First Check-In', icon_key: 'award' },
      { slug: 'first-talk', name: 'First Talk', icon_key: 'mic' },
    ],
    total_event_sessions: 4,
    total_event_attendees_checked_in: 84,
  };

  const recapView = {
    id: 'recap-e2e-1',
    event_id: E2E_EVENT_ID,
    event_title: speakerCert.event_title,
    generated_at: issuedAt,
    summary: recapSummary,
  };

  const myRecapSummaryItem = {
    ...recapView,
    event_starts_at: startsAt,
    event_ends_at: endsAt,
    event_timezone: 'Asia/Ho_Chi_Minh',
  };

  const attendeePart = {
    type: 'attendee',
    status: 'registered',
    effective_status: 'registered',
    participation_id: E2E_ATT_PART_ID,
    checked_in: true,
    registration_id: E2E_ATT_PART_ID,
    submission_id: null,
  };

  const speakerPart = {
    type: 'speaker',
    status: 'approved',
    effective_status: 'approved',
    participation_id: E2E_SPK_PART_ID,
    checked_in: false,
    registration_id: null,
    submission_id: E2E_SPK_SUB_ID,
  };

  const eventView = {
    id: E2E_EVENT_ID,
    title: speakerCert.event_title,
    description: 'Completed FCAJ Da Nang community summit for share card verification.',
    selection_criteria_note: null,
    starts_at: startsAt,
    ends_at: endsAt,
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'in_person',
      venue_name: 'FPT Complex Da Nang',
      venue_address: 'Ngu Hanh Son, Da Nang',
      online_url: null,
    },
    status: 'completed',
    capacity: 100,
    registered_count: 84,
    seats_remaining: 16,
    registration_opens_at: null,
    registration_closes_at: startsAt,
    registration_window: { opens_at: null, closes_at: startsAt, is_open: false },
    speaker_application_window: {
      enabled: true,
      closes_at: startsAt,
      is_open: false,
    },
    speaker_materials_closes_at: endsAt,
    max_speakers: 6,
    approved_speaker_count: 4,
    banner_version: '0',
    banner: null,
    published_at: startsAt,
    cancelled_at: null,
    cancellation_reason: null,
    has_recap: true,
    has_recording: false,
    recap_markdown: 'Thanks everyone for joining in Da Nang!',
    recording_url: null,
    series: null,
    topic_tags: ['cloud', 'rust'],
    qa_enabled: true,
    qa_require_check_in: true,
    intake_questions: [],
    created_at: startsAt,
    updated_at: endsAt,
    viewer: {
      participation: attendeePart,
      attendee_participation: attendeePart,
      speaker_participation: speakerPart,
      co_speaker_participation: null,
      self_service_restricted: false,
      restriction: null,
      can_manage: false,
      staff_role: null,
    },
  };

  void userId;

  return {
    attendanceCert,
    speakerCert,
    recapView,
    myRecapSummaryItem,
    eventView,
    badgesResponse: {
      earned_count: 2,
      total_count: 2,
      data: [
        {
          id: 'badge-1',
          slug: 'first-check-in',
          name: 'First Check-In',
          description: 'Checked in to your first FCAJ Da Nang community event.',
          icon_key: 'award',
          earned: true,
          awarded_at: issuedAt,
        },
        {
          id: 'badge-2',
          slug: 'first-talk',
          name: 'First Talk',
          description: 'Presented an approved technical talk at an FCAJ Da Nang meetup.',
          icon_key: 'mic',
          earned: true,
          awarded_at: issuedAt,
        },
      ],
    },
  };
}

async function installShareCardRoutes(page: Page, fixtures: ReturnType<typeof buildShareCardFixtures>) {
  await page.route(`**/api/v1/events/${E2E_EVENT_ID}`, async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify(fixtures.eventView),
    });
  });

  await page.route(`**/api/v1/events/${E2E_EVENT_ID}/program`, async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ data: [], meta: { page: 1, page_size: 25, total_pages: 0, total_items: 0 } }),
    });
  });

  await page.route(`**/api/v1/events/${E2E_EVENT_ID}/my-feedback`, async (route) => {
    await route.fulfill({
      status: 404,
      contentType: 'application/json',
      body: JSON.stringify({ error: 'not_found' }),
    });
  });

  await page.route(`**/api/v1/events/${E2E_EVENT_ID}/me/recap`, async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify(fixtures.recapView),
    });
  });

  await page.route(`**/api/v1/me/participations/${E2E_ATT_PART_ID}/certificate`, async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify(fixtures.attendanceCert),
    });
  });

  await page.route(`**/api/v1/me/participations/${E2E_SPK_PART_ID}/certificate`, async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify(fixtures.speakerCert),
    });
  });

  await page.route('**/api/v1/me/certificates*', async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        data: [fixtures.speakerCert, fixtures.attendanceCert],
        meta: { page: 1, page_size: 10, total_pages: 1, total_items: 2 },
      }),
    });
  });

  await page.route('**/api/v1/me/recaps*', async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        data: [fixtures.myRecapSummaryItem],
        meta: { page: 1, page_size: 10, total_pages: 1, total_items: 1 },
      }),
    });
  });

  await page.route('**/api/v1/me/badges', async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify(fixtures.badgesResponse),
    });
  });
}

test.describe('One-Click Share Cards across After this event, Certificate, and Engagement Hub', () => {
  test('renders PNG share cards under strict CSP across 375px, 768px, and 1440px viewports', async ({
    browser,
    request,
  }) => {
    const member = await apiRegisterAndVerify(request, {
      email: uniqueEmail('e2e-share-cards'),
      name: 'Nguyễn Minh Khoa',
      subscribe: false,
    });
    const session = await apiLogin(request, member.email, member.password);
    const fixtures = buildShareCardFixtures(session.userId, member.name);

    const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const page = await context.newPage();
    await attachCspAndErrorGuards(page);
    await installShareCardRoutes(page, fixtures);

    await loginViaUi(page, member.email, member.password);

    // 1. After this event -> Your participation -> Personal recap share card (#personal-recap opens it).
    await page.goto(`/events/${E2E_EVENT_ID}#personal-recap`);
    await expect(page.getByRole('heading', { name: 'After this event' })).toBeVisible();
    await expect(page.getByRole('heading', { name: 'Your participation' })).toBeVisible();
    await expect(page.getByRole('link', { name: 'Download attendance certificate' })).toHaveAttribute(
      'href',
      `/me/participations/${E2E_ATT_PART_ID}/certificate`,
    );
    await page.getByRole('button', { name: /share recap card/i }).click();
    await expect(page.getByRole('dialog')).toBeVisible();
    await expect(
      page.getByRole('dialog').getByRole('img', { name: /share card preview/i }),
    ).toHaveAttribute('src', /^blob:/);
    await assertCleanPage(page, 'after-this-event-recap-share-dialog');
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toBeHidden();

    // Speaker certificate page -> ShareCardDialog & download PNG (certificate sharing lives there).
    await page.goto(`/me/participations/${E2E_SPK_PART_ID}/certificate`);
    await page.getByRole('button', { name: /create share card/i }).click();

    const dialog = page.getByRole('dialog');
    await expect(dialog).toBeVisible();
    await expect(dialog.getByRole('img', { name: /share card preview/i })).toHaveAttribute(
      'src',
      /^blob:/,
    );

    // Switch to Square (1080x1080) and toggle a privacy checkbox.
    await dialog.getByRole('radio', { name: /square \(1080×1080\)/i }).click();
    await dialog.getByLabel(/show recipient name/i).uncheck({ force: true });
    await expect(dialog.getByRole('img', { name: /1080 by 1080 PNG/i })).toHaveAttribute(
      'src',
      /^blob:/,
    );

    const [download] = await Promise.all([
      page.waitForEvent('download'),
      dialog.getByRole('button', { name: /download png/i }).click(),
    ]);
    expect(download.suggestedFilename()).toMatch(/^fcaj-speaker-cert-.*-square\.png$/);
    const downloadedPath = await download.path();
    expect(downloadedPath).toBeTruthy();
    const bytes = readFileSync(downloadedPath!);
    expect(bytes.length).toBeGreaterThan(200);
    // Standard PNG magic signature: 89 50 4E 47
    expect(Array.from(bytes.subarray(0, 4))).toEqual([0x89, 0x50, 0x4e, 0x47]);

    await assertCleanPage(page, 'speaker-certificate-share-dialog');
    await dialog.getByRole('button', { name: /close dialog/i }).click();
    await expect(dialog).toBeHidden();

    // 2. Standalone Certificate page trigger across tablet viewport (768px).
    await page.setViewportSize({ width: 768, height: 1024 });
    await page.goto(`/me/participations/${E2E_ATT_PART_ID}/certificate`);
    await page.getByRole('button', { name: /create share card/i }).click();
    await expect(
      page.getByRole('dialog').getByRole('img', { name: /share card preview/i }),
    ).toHaveAttribute('src', /^blob:/);
    await assertNoHorizontalOverflow(page, 'certificate-page-768');
    await assertCleanPage(page, 'certificate-page-768');
    await page.keyboard.press('Escape');

    // 3. My Engagement Hub (Certificates, Recaps, Badges, Milestones) at mobile 375x812 viewport.
    await page.setViewportSize({ width: 375, height: 812 });
    await page.goto('/me/engagement');
    await expect(page.locator('[data-slot="my-certificates-panel"]')).toBeVisible();
    await expect(page.locator('[data-slot="my-recaps-panel"]')).toBeVisible();
    await expect(page.locator('[data-slot="my-milestones-panel"]')).toBeVisible();

    await page
      .locator('[data-slot="my-milestones-panel"]')
      .getByRole('button', { name: /share card/i })
      .first()
      .click();
    await expect(
      page.getByRole('dialog').getByRole('img', { name: /community milestone/i }),
    ).toHaveAttribute('src', /^blob:/);
    await assertNoHorizontalOverflow(page, 'engagement-hub-375');
    await assertCleanPage(page, 'engagement-hub-375');

    await context.close();
  });
});

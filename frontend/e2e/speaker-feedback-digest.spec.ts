import { expect, test } from '@playwright/test';
import {
  BASE_URL,
  assertCleanPage,
  assertNoHorizontalOverflow,
  attachCspAndErrorGuards,
  apiLogin,
  apiRegisterAndVerify,
  loginViaUi,
  uniqueEmail,
} from './helpers';

test.describe('P2-F04 Speaker feedback digest export & print view', () => {
  test('renders speaker digest card, print route with Vietnamese diacritics, and downloads under strict CSP', async ({
    browser,
    request,
  }) => {
    const speaker = await apiRegisterAndVerify(request, {
      email: uniqueEmail('e2e-spk-digest'),
      name: 'Nguyễn Văn Diễn Giả',
      subscribe: false,
    });

    const ctx = await browser.newContext({ acceptDownloads: true });
    const page = await ctx.newPage();
    await attachCspAndErrorGuards(page);
    await loginViaUi(page, speaker.email, speaker.password);

    const subId = '00000000-0000-4000-8000-00000000e2e4';
    const digestPayload = {
      submission_id: subId,
      available: true,
      viewer_role: 'co_speaker',
      rating_count: 4,
      average_rating: 4.75,
      distribution: { '1': 0, '2': 0, '3': 0, '4': 1, '5': 3 },
      min_responses_threshold: 3,
      comments_visible: true,
      comments_suppressed_reason: null,
      comments: [
        { rating: 5, comment: 'Rất hữu ích cho cộng đồng AWS tại Đà Nẵng!' },
      ],
      talk_context: {
        event_id: '00000000-0000-4000-8000-00000000e2e1',
        event_title: 'Đà Nẵng — Hội thảo AWS Tiếng Việt',
        event_starts_at: '2026-10-01T01:00:00Z',
        event_ends_at: '2026-10-01T09:00:00Z',
        event_timezone: 'Asia/Ho_Chi_Minh',
        series_title: 'FCAJ Da Nang',
        location_display: 'FPT Complex Đà Nẵng',
        topic_title: 'Kiến trúc Serverless thực chiến',
        primary_speaker_name: 'Trần Văn Chủ Tọa',
        co_speaker_names: ['Nguyễn Văn Diễn Giả'],
        session_starts_at: '2026-10-01T02:00:00Z',
        session_ends_at: '2026-10-01T03:00:00Z',
        session_room: 'Phòng Hội trường A',
      },
      session_metrics: {
        rating_count: 4,
        average_rating: 4.75,
        distribution: { '1': 0, '2': 0, '3': 0, '4': 1, '5': 3 },
        qa_questions_count: 3,
        qa_answered_count: 2,
        response_rate_of_event_check_ins_pct: 50.0,
      },
      event_metrics: {
        confirmed_attendee_count: 40,
        checked_in_attendee_count: 8,
        overall_rating_count: 14,
        overall_average_rating: 4.6,
        total_qa_questions_count: 7,
      },
      generated_at: '2026-10-02T00:00:00Z',
    };

    // Confirm BL-06 returns 404 against real backend when caller does not own the submission.
    const apiSess = await apiLogin(request, speaker.email, speaker.password);
    const liveDenied = await fetch(
      `${BASE_URL}/api/v1/me/speaker-submissions/${subId}/feedback-digest.md`,
      { headers: { Cookie: apiSess.cookieHeader } },
    );
    expect(liveDenied.status).toBe(404);

    // Fulfill co-speaker submission fallback + digest endpoints to verify full UI, downloads, and print view.
    await page.route(`**/api/v1/me/speaker-submissions/${subId}`, async (route) => {
      await route.fulfill({
        status: 404,
        contentType: 'application/json',
        body: JSON.stringify({ error: 'not_found', description: 'Not primary owner' }),
      });
    });
    await page.route(`**/api/v1/me/speaker-submissions/${subId}/feedback-summary`, async (route) => {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify(digestPayload),
      });
    });
    await page.route(
      `**/api/v1/me/speaker-submissions/${subId}/feedback-digest.md`,
      async (route) => {
        await route.fulfill({
          status: 200,
          headers: {
            'Content-Type': 'text/markdown; charset=utf-8',
            'Content-Disposition': 'attachment; filename="feedback-digest-e2e.md"',
          },
          body: '# AWS Cloud Club Da Nang (FCAJ)\n\nKiến trúc Serverless thực chiến\n',
        });
      },
    );
    await page.route(
      `**/api/v1/me/speaker-submissions/${subId}/feedback-digest.pdf`,
      async (route) => {
        await route.fulfill({
          status: 200,
          headers: {
            'Content-Type': 'application/pdf',
            'Content-Disposition': 'attachment; filename="feedback-digest-e2e.pdf"',
          },
          body: '%PDF-1.4\n%%EOF\n',
        });
      },
    );

    // Co-speaker detail fallback & downloads
    await page.goto(`/me/submissions/${subId}`);
    await expect(
      page.getByRole('heading', { name: 'Kiến trúc Serverless thực chiến' }),
    ).toBeVisible();
    await expect(page.getByText('Co-speaker view')).toBeVisible();
    await assertCleanPage(page, 'co-speaker submission feedback view');
    await assertNoHorizontalOverflow(page, 'co-speaker submission feedback view');

    const [mdDownload] = await Promise.all([
      page.waitForEvent('download'),
      page.getByRole('button', { name: /Download Markdown/i }).click(),
    ]);
    expect(mdDownload.suggestedFilename()).toBe('feedback-digest-e2e.md');

    const [pdfDownload] = await Promise.all([
      page.waitForEvent('download'),
      page.getByRole('button', { name: /Download PDF/i }).click(),
    ]);
    expect(pdfDownload.suggestedFilename()).toBe('feedback-digest-e2e.pdf');

    // Navigate to print view and verify print CSS + strict CSP
    await page.getByRole('link', { name: /Print \/ Save PDF/i }).click();
    await expect(page).toHaveURL(`/me/speaker-submissions/${subId}/feedback-digest/print`);
    await expect(
      page.getByRole('heading', { name: 'Kiến trúc Serverless thực chiến' }),
    ).toBeVisible();
    await expect(page.getByText('Đà Nẵng — Hội thảo AWS Tiếng Việt')).toBeVisible();
    await expect(page.locator('[style]')).toHaveCount(0);
    await assertCleanPage(page, 'speaker digest print view');
    await assertNoHorizontalOverflow(page, 'speaker digest print view');

    await page.emulateMedia({ media: 'print' });
    await expect(page.locator('.digest-print-toolbar')).toBeHidden();
    await expect(page.locator('.digest-print-sheet')).toBeVisible();

    await ctx.close();
  });
});

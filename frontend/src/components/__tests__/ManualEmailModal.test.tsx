import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { EMAIL_NOTIFICATION_TYPES, emailSkippedReasonLabel } from '../../lib/format';
import { MANUAL_EMAIL_CATALOG, ManualEmailModal } from '../admin/ManualEmailModal';
import { AdminNotificationsPage } from '../../pages/admin/AdminNotificationsPage';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { AdminEmailView, ManualDispatchPayload } from '../../types/api';

function jsonResponse(body: unknown, status = 200) {
  return Promise.resolve(
    new Response(JSON.stringify(body), {
      status,
      headers: { 'Content-Type': 'application/json' },
    }),
  );
}

describe('Finding 14 — ManualEmailModal & AdminNotificationsPage integrations', () => {
  beforeEach(() => {
    setCsrfToken('csrf-admin');
  });

  afterEach(() => {
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  it('exposes all operational and preview email types including speaker_submission_revision_requested, validates preconditions, dispatches Auth/Single/Audience emails, and runs CSP-safe Preview/Test-send', async () => {
    expect(MANUAL_EMAIL_CATALOG).toHaveLength(19);
    expect(MANUAL_EMAIL_CATALOG.some((item) => item.value === 'post_event_followup')).toBe(true);
    for (const notifType of EMAIL_NOTIFICATION_TYPES) {
      expect(MANUAL_EMAIL_CATALOG.some((item) => item.value === notifType)).toBe(true);
    }
    expect(emailSkippedReasonLabel('superseded_schedule_revision')).toBe(
      'A newer event schedule is available',
    );
    expect(emailSkippedReasonLabel('opted_out')).toBe('Recipient opted out of notifications');

    const dispatchCalls: ManualDispatchPayload[] = [];
    const previewCalls: Record<string, unknown>[] = [];
    const testSendCalls: Record<string, unknown>[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.includes('/api/v1/admin/users')) {
        return jsonResponse({
          data: [
            {
              id: 'usr-99',
              name: 'Lê Hoàng An',
              email: 'an.le@example.com',
              role: 'user',
              status: 'active',
              status_reason: null,
              status_changed_at: null,
              last_login_at: null,
              email_verified_at: null,
              email_verified: false,
              created_at: '2026-11-01T00:00:00Z',
            },
          ],
          meta: { page: 1, page_size: 8, total_items: 1, total_pages: 1 },
        });
      }
      if (url.includes('/api/v1/admin/events')) {
        return jsonResponse({
          data: [
            {
              id: 'ev-99',
              title: 'Tech Summit 2026',
              status: 'published',
              starts_at: '2027-01-15T02:00:00Z',
              ends_at: '2027-01-15T05:00:00Z',
              timezone: 'Asia/Ho_Chi_Minh',
              location: {
                type: 'hybrid',
                venue_name: 'Hội trường 1',
                venue_address: 'Hà Nội',
                online_url: 'https://secret.example.com/room',
              },
              capacity: 200,
              registered_count: 45,
              seats_remaining: 155,
              registration_closes_at: null,
              speaker_application_window: { enabled: true, closes_at: null, is_open: true },
              speaker_materials_closes_at: null,
              max_speakers: 5,
              approved_speaker_count: 2,
              published_at: '2026-11-01T00:00:00Z',
              cancelled_at: null,
              cancellation_reason: null,
              created_at: '2026-11-01T00:00:00Z',
              updated_at: '2026-11-01T00:00:00Z',
            },
          ],
          meta: { page: 1, page_size: 8, total_items: 1, total_pages: 1 },
        });
      }
      if (url.endsWith('/api/v1/admin/emails/dispatch')) {
        const body = JSON.parse(String(init?.body)) as ManualDispatchPayload;
        dispatchCalls.push(body);
        if (body.email_type === 'verification') {
          return jsonResponse(
            {
              kind: 'auth_queued',
              email_type: 'verification',
              user_id: body.user_id,
              recipient_email_masked: 'a***@example.com',
            },
            202,
          );
        }
        if (body.scope === 'single_user') {
          return jsonResponse(
            {
              kind: 'notification_queued',
              email: {
                id: 'em-single-1',
                recipient_email: 'a***@example.com',
                notification_type: body.email_type,
                status: 'pending',
                attempts: 0,
                last_error: null,
                skipped_reason: null,
                created_at: '2026-11-18T05:00:00Z',
                sent_at: null,
              },
            },
            202,
          );
        }
        return jsonResponse(
          {
            kind: 'fanout_queued',
            email_type: body.email_type,
            event_id: body.event_id,
            outbox_status: 'pending',
          },
          202,
        );
      }
      if (url.endsWith('/api/v1/admin/emails/preview')) {
        const body = JSON.parse(String(init?.body)) as Record<string, unknown>;
        previewCalls.push(body);
        const variantDecision =
          typeof body.variant === 'object' && body.variant !== null
            ? (body.variant as { decision?: string }).decision
            : undefined;
        if (body.email_type === 'attendee_application_reviewed' && variantDecision === 'approved') {
          return jsonResponse({
            email_type: 'attendee_application_reviewed',
            family: 'event_notification',
            subject: '[TEST] Your registration result: Rust Workshop',
            text: 'Demo Ticket ID: DEMO-NOTV-ALID-QR00-PRVW',
            html: '<div>Demo Ticket ID: DEMO-NOTV-ALID-QR00-PRVW</div>',
            preview_qr_ticket_id: 'DEMO-NOTV-ALID-QR00-PRVW',
            preview_qr_payload: 'PREVIEW-NOT-A-VALID-TICKET',
            preview_qr_png_base64:
              'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
          });
        }
        return jsonResponse({
          email_type: String(body.email_type),
          family: 'event_notification',
          subject: '[THỬ NGHIỆM] Kết quả xét duyệt đề xuất diễn giả',
          text: 'Xin chào Nguyễn Văn An — Đề xuất đã được duyệt.',
          html: '<p style="color:red">Không thực thi inline HTML</p>',
        });
      }
      if (url.endsWith('/api/v1/admin/emails/send-test')) {
        const body = JSON.parse(String(init?.body)) as Record<string, unknown>;
        testSendCalls.push(body);
        return jsonResponse({
          sent: true,
          email_type: String(body.email_type),
          to_email_masked: 'q***@example.com',
          subject: '[THỬ NGHIỆM] Kết quả xét duyệt đề xuất diễn giả',
        });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    const onDispatched = vi.fn();
    const { container } = render(
      <MemoryRouter>
        <ManualEmailModal open onClose={() => undefined} onDispatched={onDispatched} />
      </MemoryRouter>,
    );

    const selectType = screen.getByLabelText(/Operational email type/i) as HTMLSelectElement;
    expect(selectType.querySelectorAll('option')).toHaveLength(17);
    expect(
      selectType.querySelector('option[value="post_event_followup"]'),
    ).not.toBeNull();
    expect(selectType.querySelectorAll('optgroup')).toHaveLength(3);
    expect(
      selectType.querySelector('option[value="speaker_submission_revision_requested"]'),
    ).not.toBeNull();
    expect(
      selectType.querySelector('option[value="speaker_submission_revoked"]'),
    ).not.toBeNull();

    // 1. Operational Auth dispatch (verification)
    fireEvent.change(selectType, { target: { value: 'verification' } });
    expect(screen.getByText(/email_verified_at IS NULL/i)).toBeInTheDocument();

    const userSearch = screen.getByLabelText(/Recipient/i);
    fireEvent.focus(userSearch);
    fireEvent.change(userSearch, { target: { value: 'Hoàng' } });
    const userOption = await screen.findByRole('option', { name: /Lê Hoàng An/i });
    fireEvent.click(userOption);

    fireEvent.click(screen.getByRole('button', { name: /Send live email/i }));
    expect(dispatchCalls).toHaveLength(0);
    let confirmDialog = await screen.findByRole('dialog', { name: /Confirm send live email/i });
    expect(within(confirmDialog).getByText('1')).toBeInTheDocument();
    expect(within(confirmDialog).getByText(/Recipient: an\.le@example\.com/i)).toBeInTheDocument();
    fireEvent.click(within(confirmDialog).getByRole('button', { name: 'Send live email' }));
    expect(await screen.findByText(/a\*\*\*@example\.com/i)).toBeInTheDocument();
    expect(dispatchCalls[0]).toEqual({
      email_type: 'verification',
      scope: 'single_user',
      user_id: 'usr-99',
      event_id: null,
      submission_id: null,
    });
    expect(onDispatched).toHaveBeenCalledTimes(1);

    // 2. Operational Event-Audience fan-out dispatch (event_reminder_24h)
    fireEvent.change(selectType, { target: { value: 'event_reminder_24h' } });
    fireEvent.click(screen.getByLabelText(/All eligible recipients of the event/i));

    const eventSearch = screen.getByLabelText(/Target event/i);
    fireEvent.focus(eventSearch);
    fireEvent.change(eventSearch, { target: { value: 'Summit' } });
    const eventOption = await screen.findByRole('option', { name: /Tech Summit 2026/i });
    fireEvent.click(eventOption);

    fireEvent.click(screen.getByRole('button', { name: /Send live email/i }));
    expect(dispatchCalls).toHaveLength(1);
    confirmDialog = await screen.findByRole('dialog', { name: /Confirm send live email/i });
    expect(within(confirmDialog).getByText('All eligible recipients')).toBeInTheDocument();
    expect(within(confirmDialog).getByText(/Tech Summit 2026/i)).toBeInTheDocument();
    fireEvent.click(within(confirmDialog).getByRole('button', { name: 'Send to entire audience' }));
    expect(await screen.findByText(/Outbox: pending/i)).toBeInTheDocument();
    expect(dispatchCalls[1]).toEqual({
      email_type: 'event_reminder_24h',
      scope: 'event_audience',
      event_id: 'ev-99',
      user_id: null,
      submission_id: null,
    });

    // 2b. Operational single-recipient Finding 10 speaker_submission_revision_requested dispatch
    fireEvent.change(selectType, {
      target: { value: 'speaker_submission_revision_requested' },
    });
    expect(screen.getByText(/in changes requested status \(revision_requested\)/i)).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText(/Speaker proposal ID/i), {
      target: { value: 'sub-rev-42' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Send live email/i }));
    expect(dispatchCalls).toHaveLength(2);
    confirmDialog = await screen.findByRole('dialog', { name: /Confirm send live email/i });
    fireEvent.click(within(confirmDialog).getByRole('button', { name: 'Send live email' }));
    expect(
      await screen.findByText(/Queued the notification email to a\*\*\*@example\.com/i),
    ).toBeInTheDocument();
    expect(dispatchCalls[2]).toEqual({
      email_type: 'speaker_submission_revision_requested',
      scope: 'single_user',
      event_id: 'ev-99',
      user_id: 'usr-99',
      submission_id: 'sub-rev-42',
    });

    // 3. Switch to Tab 2: Preview & Test Send (every live + previewOnly ManualEmailKind option)
    fireEvent.click(screen.getByRole('tab', { name: /Preview & test send/i }));
    const previewTypeSelect = screen.getByLabelText(/Email template to test/i) as HTMLSelectElement;
    expect(previewTypeSelect.querySelectorAll('option')).toHaveLength(19);
    expect(
      previewTypeSelect.querySelector('option[value="post_event_followup"]'),
    ).not.toBeNull();
    expect(previewTypeSelect.querySelectorAll('optgroup')).toHaveLength(3);
    expect(
      previewTypeSelect.querySelector('option[value="speaker_submission_revision_requested"]'),
    ).not.toBeNull();
    for (const retired of ['extra_slot_allocated', 'waitlist_joined', 'speaker_fallback_unavailable']) {
      expect(previewTypeSelect.querySelector(`option[value="${retired}"]`)).toBeNull();
    }

    fireEvent.change(previewTypeSelect, { target: { value: 'speaker_submission_reviewed' } });
    fireEvent.change(screen.getByLabelText(/Review decision/i), {
      target: { value: 'rejected' },
    });

    fireEvent.click(screen.getByRole('button', { name: /Preview template/i }));
    expect(
      await screen.findByText(/Xin chào Nguyễn Văn An — Đề xuất đã được duyệt/i),
    ).toBeInTheDocument();
    expect(previewCalls[0]).toMatchObject({
      email_type: 'speaker_submission_reviewed',
      variant: { decision: 'rejected' },
    });

    // Switch preview format to HTML source inside safe <pre><code> — zero [style] attributes injected into DOM
    fireEvent.click(screen.getByRole('tab', { name: /HTML source/i }));
    expect(
      await screen.findByText('<p style="color:red">Không thực thi inline HTML</p>'),
    ).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();

    // Approved preview with demo QR renders PNG via Blob URL and keeps [style] empty
    const origCreateObjectUrl = URL.createObjectURL;
    const origRevokeObjectUrl = URL.revokeObjectURL;
    const createdBlobUrls: string[] = [];
    URL.createObjectURL = vi.fn(() => {
      const url = 'blob:http://localhost/demo-qr';
      createdBlobUrls.push(url);
      return url;
    });
    URL.revokeObjectURL = vi.fn();
    try {
      fireEvent.change(previewTypeSelect, { target: { value: 'attendee_application_reviewed' } });
      fireEvent.change(screen.getByLabelText(/Review decision/i), {
        target: { value: 'approved' },
      });
      fireEvent.click(screen.getByRole('button', { name: /Preview template/i }));
      const qrImg = await screen.findByAltText('Demonstration check-in QR preview');
      expect(qrImg).toHaveAttribute('src', 'blob:http://localhost/demo-qr');
      expect(screen.getByText('DEMO-NOTV-ALID-QR00-PRVW')).toBeInTheDocument();
      expect(createdBlobUrls.length).toBeGreaterThanOrEqual(1);
      expect(container.querySelector('[style]')).toBeNull();
    } finally {
      URL.createObjectURL = origCreateObjectUrl;
      URL.revokeObjectURL = origRevokeObjectUrl;
    }

    fireEvent.change(previewTypeSelect, { target: { value: 'speaker_submission_reviewed' } });

    // Send test email
    fireEvent.change(screen.getByLabelText(/Email to receive the test/i), {
      target: { value: 'qa@example.com' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Send test email/i }));
    expect(testSendCalls).toHaveLength(0);
    confirmDialog = await screen.findByRole('dialog', { name: /Confirm send test email/i });
    expect(within(confirmDialog).getByText(/^Test recipient: qa@example\.com/)).toBeInTheDocument();
    fireEvent.click(within(confirmDialog).getByRole('button', { name: 'Send test email' }));
    expect(await screen.findByText(/q\*\*\*@example\.com/i)).toBeInTheDocument();
    expect(testSendCalls[0]).toMatchObject({
      email_type: 'speaker_submission_reviewed',
      to_email: 'qa@example.com',
    });
  });

  it('displays skipped_reason labels and enables "Resend" via API-106 across sent, failed, and skipped rows on AdminNotificationsPage', async () => {
    const rows: AdminEmailView[] = [
      {
        id: 'em-sent',
        recipient_email: 'sent@example.com',
        notification_type: 'event_reminder_24h',
        status: 'sent',
        attempts: 1,
        last_error_code: null,
        last_error: null,
        event: null,
        failed_at: null,
        skipped_reason: null,
        created_at: '2026-11-18T01:00:00Z',
        sent_at: '2026-11-18T01:00:05Z',
      },
      {
        id: 'em-skipped',
        recipient_email: 'skip@example.com',
        notification_type: 'event_published',
        status: 'skipped',
        attempts: 0,
        last_error_code: null,
        last_error: null,
        event: null,
        failed_at: null,
        skipped_reason: 'unsubscribed',
        created_at: '2026-11-18T02:00:00Z',
        sent_at: null,
      },
      {
        id: 'em-failed',
        recipient_email: 'fail@example.com',
        notification_type: 'event_cancelled',
        status: 'failed',
        attempts: 3,
        last_error_code: 'smtp_421',
        last_error: 'SMTP 421 temporary failure',
        event: null,
        failed_at: '2026-11-18T03:05:00Z',
        skipped_reason: null,
        created_at: '2026-11-18T03:00:00Z',
        sent_at: null,
      },
      {
        id: 'em-pending',
        recipient_email: 'pend@example.com',
        notification_type: 'speaker_submission_revision_requested',
        status: 'pending',
        attempts: 0,
        last_error_code: null,
        last_error: null,
        event: null,
        failed_at: null,
        skipped_reason: null,
        created_at: '2026-11-18T04:00:00Z',
        sent_at: null,
      },
    ];

    const resendUrls: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.includes('/api/v1/admin/email-notifications/') && url.endsWith('/resend') && init?.method === 'POST') {
        resendUrls.push(url);
        return jsonResponse({ ...rows[0], status: 'pending' }, 202);
      }
      if (url.includes('/api/v1/admin/email-notifications')) {
        return jsonResponse({
          data: rows,
          meta: { page: 1, page_size: 20, total_items: 4, total_pages: 1 },
        });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/notifications']}>
        <AdminNotificationsPage />
      </MemoryRouter>,
    );

    expect(await screen.findByText('sent@example.com')).toBeInTheDocument();
    expect(screen.getByText('skip@example.com')).toBeInTheDocument();
    expect(screen.getByText('Recipient opted out of notifications')).toBeInTheDocument();
    expect(screen.getByText('SMTP 421 temporary failure')).toBeInTheDocument();
    expect(
      within(screen.getByText('pend@example.com').closest('tr')!).getByText(
        'Proposal changes requested',
      ),
    ).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();

    // sent, skipped, failed all have "Resend"; pending does not
    const sentRow = screen.getByText('sent@example.com').closest('tr')!;
    const skippedRow = screen.getByText('skip@example.com').closest('tr')!;
    const failedRow = screen.getByText('fail@example.com').closest('tr')!;
    const pendingRow = screen.getByText('pend@example.com').closest('tr')!;

    expect(within(sentRow).getByRole('button', { name: /Resend/i })).toBeInTheDocument();
    expect(within(skippedRow).getByRole('button', { name: /Resend/i })).toBeInTheDocument();
    expect(within(failedRow).getByRole('button', { name: /Resend/i })).toBeInTheDocument();
    expect(within(pendingRow).queryByRole('button', { name: /Resend/i })).toBeNull();

    // Clicking "Resend" on sent row hits API-106 (/resend)
    fireEvent.click(within(sentRow).getByRole('button', { name: /Resend/i }));
    await waitFor(() => {
      expect(resendUrls[0]).toContain('/api/v1/admin/email-notifications/em-sent/resend');
    });
    expect(await screen.findByText(/Email queued for resend/i)).toBeInTheDocument();

    // Header CTA opens ManualEmailModal
    fireEvent.click(screen.getByRole('button', { name: /Send email manually/i }));
    expect(
      await screen.findByRole('dialog', { name: /Send and test emails manually/i }),
    ).toBeInTheDocument();
  });
});

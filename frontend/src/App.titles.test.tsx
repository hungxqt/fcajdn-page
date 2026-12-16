import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, render, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import App from './App';
import {
  DEFAULT_DOCUMENT_TITLE,
  resetDocumentTitleTrackerForTest,
} from './lib/useDocumentTitle';
import { clearCsrfToken, setCsrfToken } from './lib/csrf';

const PUBLIC_EVENT = {
  id: 'ev-pub-1',
  title: 'Workshop Rust Cơ Bản',
  description: 'Giới thiệu Rust và hệ sinh thái web.',
  status: 'published',
  starts_at: '2027-08-15T02:00:00Z',
  ends_at: '2027-08-15T06:00:00Z',
  timezone: 'Asia/Ho_Chi_Minh',
  location: {
    type: 'in_person',
    venue_name: 'Hội trường A',
    venue_address: 'Đà Nẵng',
    online_url: null,
  },
  capacity: 60,
  registered_count: 10,
  seats_remaining: 50,
  registration_closes_at: null,
  registration_window: {
    is_open: true,
    closes_at: null,
  },
  speaker_application_window: {
    enabled: true,
    closes_at: null,
    is_open: true,
    max_speakers: 4,
    approved_speaker_count: 1,
  },
  speaker_materials_closes_at: null,
  max_speakers: 4,
  approved_speaker_count: 1,
  pending_application_count: 0,
  published_at: '2027-01-10T00:00:00Z',
  cancelled_at: null,
  cancellation_reason: null,
  created_at: '2027-01-01T00:00:00Z',
  updated_at: '2027-01-05T00:00:00Z',
  viewer: null,
};

const CANCELLED_EVENT = {
  ...PUBLIC_EVENT,
  id: 'ev-canc-1',
  title: 'Hội thảo Tạm Hoãn',
  status: 'cancelled',
  cancelled_at: '2027-01-12T00:00:00Z',
};

const ADMIN_EVENT = {
  ...PUBLIC_EVENT,
  id: 'ev-admin-1',
  title: 'Workshop Kiến Trúc Loco',
};

function paginatedEmpty() {
  return {
    data: [],
    meta: { page: 1, page_size: 12, total_pages: 0, total_items: 0 },
  };
}

function jsonResp(body: unknown, status = 200) {
  return Promise.resolve(
    new Response(JSON.stringify(body), {
      status,
      headers: { 'Content-Type': 'application/json' },
    }),
  );
}

function installFetchMock(role: 'guest' | 'user' | 'admin') {
  return vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
    const url = typeof input === 'string' ? input : input.toString();

    if (url === '/api/v1/auth/bootstrap' || url === '/api/v1/auth/csrf') {
      return jsonResp({ error: 'not_found' }, 404);
    }

    if (url === '/api/v1/me') {
      if (role === 'guest') {
        return jsonResp({ error: 'unauthorized', description: 'Unauthorized' }, 401);
      }
      return jsonResp({
        id: role === 'admin' ? 'admin-1' : 'user-1',
        email:
          role === 'admin'
            ? 'admin-secret-email@example.com'
            : 'member-secret-email@example.com',
        name: role === 'admin' ? 'Admin Reviewer' : 'Nguyễn Văn Member',
        role,
        status: 'active',
        email_verified: true,
        has_password: true,
        created_at: '2026-01-01T00:00:00Z',
      });
    }

    if (url === '/api/v1/events/ev-pub-1') return jsonResp(PUBLIC_EVENT);
    if (url === '/api/v1/events/ev-canc-1') return jsonResp(CANCELLED_EVENT);
    if (url === '/api/v1/events/ev-admin-1' || url === '/api/v1/admin/events/ev-admin-1') {
      return jsonResp(ADMIN_EVENT);
    }
    if (url === '/api/v1/events/ev-missing') {
      return jsonResp({ error: 'not_found', description: 'Không tìm thấy' }, 404);
    }
    if (url === '/api/v1/speakers/spk-1') {
      return jsonResp({
        speaker: {
          id: 'spk-1',
          name: 'Lê Minh Khôi',
          headline: 'Staff Systems Engineer',
          bio: null,
          avatar_url: null,
          github_url: null,
          linkedin_url: null,
          website_url: null,
        },
        talks: [],
        total_talks: 0,
      });
    }
    if (url === '/api/v1/speakers/spk-missing') {
      return jsonResp({ error: 'not_found', description: 'Không tìm thấy' }, 404);
    }
    if (url.includes('/program')) return jsonResp(paginatedEmpty());

    if (url === '/api/v1/me/notification-preferences') {
      return jsonResp({
        data: [{ type: 'event_published', email_enabled: true }],
      });
    }
    if (url === '/api/v1/me/email-ownership-policy') {
      return jsonResp({
        email_ownership_required_for_registrations: false,
        email_ownership_required_for_speaker_submissions: false,
        otp_expiry_minutes: 15,
        max_requests_per_hour: 3,
      });
    }
    if (url === '/api/v1/notification-preferences/unsubscribe') {
      return jsonResp({ status: 'unsubscribed' });
    }
    if (url.startsWith('/api/v1/me/registrations')) {
      return jsonResp({
        data: [
          {
            id: 'part-1',
            status: 'registered',
            effective_status: 'registered',
            applied_at: '2027-01-10T00:00:00Z',
            registered_at: '2027-01-11T00:00:00Z',
            cancelled_at: null,
            can_cancel_until: null,
            application: { reason: 'Learn Rust', reviewed_at: null },
            event: {
              id: 'ev-pub-1',
              title: 'Workshop Rust Cơ Bản',
              status: 'published',
              starts_at: '2027-08-15T02:00:00Z',
              ends_at: '2027-08-15T06:00:00Z',
            },
          },
        ],
        meta: { page: 1, page_size: 100, total_pages: 1, total_items: 1 },
      });
    }
    if (url.startsWith('/api/v1/me/speaker-submissions') && !url.includes('/sub-1')) {
      return jsonResp(paginatedEmpty());
    }
    if (url === '/api/v1/me/participations/part-1/ticket' || url === '/api/v1/me/participations/part-spk-1/ticket') {
      const isSpeaker = url.includes('part-spk-1');
      return jsonResp({
        ticket_id: '00129C10BD63E08452AC',
        qr_payload: 'EH1:00129C10BD63E08452AC',
        participation_id: isSpeaker ? 'part-spk-1' : 'part-1',
        participant: { name: 'Nguyễn Văn Member', type: isSpeaker ? 'speaker' : 'attendee' },
        event: {
          id: 'ev-pub-1',
          title: 'Community Rust & React Sharing',
          starts_at: '2027-08-15T02:00:00Z',
          ends_at: '2027-08-15T06:00:00Z',
          timezone: 'Asia/Ho_Chi_Minh',
        },
        issued_at: '2027-08-01T00:00:00Z',
        admission_status: 'eligible',
        blocked_reason: null,
        check_in_opens_at: '2027-08-15T00:00:00Z',
        check_in_closes_at: '2027-08-15T06:00:00Z',
        checked_in_at: null,
      });
    }
    if (url === '/api/v1/me/speaker-submissions/sub-1') {
      return jsonResp({
        id: 'sub-1',
        event: {
          id: 'ev-pub-1',
          title: 'Workshop Rust Cơ Bản',
          status: 'published',
          starts_at: '2027-08-15T02:00:00Z',
        },
        topic_title: 'Loco Framework Patterns',
        topic_description: 'Thiết kế API sạch với Loco.',
        speaker_bio: 'Rust engineer',
        tags: ['loco'],
        estimated_duration_minutes: 30,
        notes_to_admin: null,
        status: 'pending',
        review_note: null,
        reviewed_at: null,
        file: null,
        submitted_at: '2027-01-10T00:00:00Z',
        updated_at: '2027-01-10T00:00:00Z',
        can_upload_files: true,
        slide_sharing_consent: false,
      });
    }

    if (url === '/api/v1/admin/events/ev-admin-1/capacity') {
      return jsonResp({
        event_id: 'ev-admin-1',
        event_status: 'published',
        is_expired: false,
        base_capacity: 60,
        venue_capacity_limit: null,
        effective_venue_limit: 60,
        general_registered_count: 10,
        general_seats_remaining: 50,
        eligible_general_pending_count: 0,
        open_general_review_slots: 50,
        over_staged_general_pending_count: 0,
        targeted_pending_count: 0,
        allocated_extra_count: 0,
        active_allocated_extra_count: 0,
        consumed_extra_count: 0,
        expired_extra_count: 0,
        released_extra_count: 0,
        active_extra_capacity: 0,
        effective_capacity: 60,
        total_registered_count: 10,
        total_extra_slots_allocated: 0,
        seats_remaining: 50,
        waitlist_count: 0,
        eligible_waitlist_count: 0,
        stalled_pending_count: 0,
        oldest_pending_age_seconds: null,
        pending_review_threshold_hours: 24,
        auto_promoted_count: 0,
        recent_audits: [],
      });
    }
    if (url === '/api/v1/admin/events/ev-admin-1/extra-slots') {
      return jsonResp({ data: [], items: [] });
    }
    if (url === '/api/v1/admin/events/ev-admin-1/notification-summary') {
      return jsonResp({
        event_published: { pending: 0, sending: 0, sent: 0, failed: 0 },
        event_cancelled: { pending: 0, sending: 0, sent: 0, failed: 0 },
      });
    }
    if (url === '/api/v1/admin/registrations/reg-1') {
      return jsonResp({
        id: 'reg-1',
        status: 'pending',
        effective_status: 'pending',
        capacity_source: null,
        applied_at: '2027-01-10T00:00:00Z',
        registered_at: null,
        cancelled_at: null,
        reason: 'Muốn học Rust.',
        reviewed_at: null,
        review_note: null,
        reviewed_by: null,
        applicant: {
          id: 'user-2',
          name: 'Trần Thảo Vy',
          email: 'vy@example.com',
          status: 'active',
        },
        event: {
          id: 'ev-pub-1',
          title: 'Workshop Rust Cơ Bản',
          status: 'published',
          starts_at: '2027-08-15T02:00:00Z',
          capacity: 60,
          registered_count: 10,
          seats_remaining: 50,
        },
        application: {
          reason: 'Muốn học Rust.',
          reviewed_by: null,
          reviewed_at: null,
          review_note: null,
        },
        review: {
          can_approve: true,
          can_reject: true,
          can_revoke: true,
          approve_blocked_reason: null,
          reject_blocked_reason: null,
          revoke_blocked_reason: null,
        },
        has_checked_in: false,
        active_restriction: null,
      });
    }
    if (url === '/api/v1/admin/speaker-submissions/sub-admin-1') {
      return jsonResp({
        id: 'sub-admin-1',
        event: {
          id: 'ev-pub-1',
          title: 'Workshop Rust Cơ Bản',
          status: 'published',
          starts_at: '2027-08-15T02:00:00Z',
        },
        applicant: {
          id: 'user-2',
          name: 'Other Applicant',
          email: 'applicant@example.com',
        },
        topic_title: 'Loco Framework Patterns',
        topic_description: 'Building clean APIs.',
        speaker_bio: 'Backend dev',
        tags: ['loco'],
        estimated_duration_minutes: 30,
        notes_to_admin: null,
        status: 'pending',
        reviewed_by: null,
        reviewed_at: null,
        review_note: null,
        approved_by: null,
        approved_at: null,
        approval_note: null,
        reviewed_from_status: null,
        has_checked_in: false,
        review: {
          can_approve: true,
          can_request_changes: true,
          can_reject: true,
          can_revoke: true,
          approve_blocked_reason: null,
          request_changes_blocked_reason: null,
          reject_blocked_reason: null,
          revoke_blocked_reason: null,
        },
        active_restriction: null,
        file: null,
        submitted_at: '2027-01-10T00:00:00Z',
        updated_at: '2027-01-10T00:00:00Z',
      });
    }
    if (url === '/api/v1/admin/users/user-target-1') {
      return jsonResp({
        id: 'user-target-1',
        email: 'target-secret-email@example.com',
        name: 'Nguyễn Minh Quân',
        role: 'user',
        status: 'active',
        status_reason: null,
        status_changed_at: null,
        last_login_at: '2026-11-10T03:00:00Z',
        email_verified: true,
        email_verified_at: '2026-06-01T00:00:00Z',
        has_password: true,
        verification: { status: 'verified', method: 'email', verified_at: '2026-06-01T00:00:00Z' },
        email_ownership: { status: 'proven', verified_at: '2026-06-01T00:00:00Z' },
        created_at: '2026-06-01T00:00:00Z',
        registration_count: 1,
        pending_application_count: 0,
        speaker_submission_count: 0,
        verification_audit: null,
        ownership_audit: null,
      });
    }
    if (url === '/api/v1/admin/users/user-target-1/attendance') {
      return jsonResp({
        registrations_count: 0,
        attended_count: 0,
        no_show_count: 0,
        history: [],
      });
    }
    if (url === '/api/v1/admin/settings/email-ownership') {
      return jsonResp({
        mode: 'off',
        require_for_registrations: false,
        require_for_speaker_submissions: false,
        updated_at: null,
        updated_by: null,
        recent_audits: [],
      });
    }
    if (url.startsWith('/api/v1/admin/chatops/endpoints')) {
      return jsonResp({ endpoints: [], max_endpoints: 20, chatops_enabled: true });
    }
    if (url.startsWith('/api/v1/admin/chatops/deliveries')) {
      return jsonResp(paginatedEmpty());
    }
    if (url === '/api/v1/admin/ops/health') {
      return jsonResp({
        healthy: true,
        generated_at: '2026-11-17T16:45:00Z',
        breaches: [],
        outbox: {
          pending: 0,
          processing: 0,
          failed: 0,
          oldest_unfinished_age_secs: 0,
          expired_leases_5m: 0,
        },
        email_notifications: {
          pending: 0,
          sending: 0,
          sent_1h: 0,
          failed_1h: 0,
          pending_stale_1h: 0,
          expired_leases_5m: 0,
        },
        queue: {
          queued: 0,
          backlog_5m: 0,
          failed_1h: 0,
          failed_total: 0,
          table_missing: false,
        },
        invariants: {
          registration_counter_drift: 0,
          approved_speaker_count_drift: 0,
          published_without_outbox: 0,
          attendee_without_application: 0,
          attendee_decision_mismatch: 0,
          attendee_self_review: 0,
          active_participation_duplicates: 0,
          waitlisted_with_active_conflict: 0,
          waitlisted_without_application: 0,
          orphan_requested_fallbacks: 0,
          activated_fallback_mismatch: 0,
          waitlist_promotion_stall: 0,
          pending_application_count: 0,
          pending_oldest_age_secs: 0,
        },
        storage_cleanup: {
          submission_files_stale_pending: 0,
          submission_files_unpurged_1h: 0,
          submission_files_unpurged_24h: 0,
          avatars_stale_pending: 0,
          avatars_retired_unpurged_1h: 0,
          avatars_retired_unpurged_24h: 0,
          banners_stale_pending: 0,
          banners_retired_unpurged_1h: 0,
          banners_retired_unpurged_24h: 0,
          oldest_unpurged_age_secs: 0,
        },
        chatops: {
          pending: 0,
          failed_1h: 0,
          expired_leases_5m: 0,
          auto_disabled_endpoints: 0,
        },
      });
    }

    if (url.startsWith('/api/v1/community/impact')) {
      return jsonResp({
        generated_at: '2026-12-06T09:00:00Z',
        window: '12m',
        granularity: 'monthly',
        timezone: 'Asia/Ho_Chi_Minh',
        headline: {
          total_community_members: 100,
          active_community_members: 90,
          unique_participants: 60,
          completed_events: 5,
          upcoming_events: 1,
          events_per_month: 0.5,
          knowledge_sharing_hours: 10,
          participant_learning_hours: 120,
          retention_rate_pct: 40,
          total_qa_questions: 12,
          total_reactions: 50,
          total_poll_votes: 20,
          avg_feedback_rating: null,
          feedback_response_count: 2,
        },
        timeline: [],
        speakers: {
          unique_speakers: 5,
          first_time_speakers: 3,
          returning_speakers: 2,
          total_talks_delivered: 6,
        },
        volunteers: { unique_volunteers: 4, completed_shifts: 8, volunteer_hours: 16 },
        resources: {
          published_resources_total: 10,
          published_slides: 4,
          published_recordings: 3,
          published_repositories: 2,
          supplemental_guides: 1,
          total_resource_accesses: null,
        },
        topics: {
          topics_suggested: 5,
          topics_delivered: 2,
          total_votes: 18,
          fulfillment_rate_pct: 40,
        },
        series_highlights: [],
        top_tags: [],
      });
    }

    return jsonResp(paginatedEmpty());
  });
}

describe('App WCAG 2.4.2 dynamic document.title integration across all live routes', () => {
  let cspViolations: SecurityPolicyViolationEvent[] = [];
  const onCspViolation = (e: Event) => {
    cspViolations.push(e as SecurityPolicyViolationEvent);
  };

  beforeEach(() => {
    window.localStorage.clear();
    clearCsrfToken();
    resetDocumentTitleTrackerForTest();
    document.title = DEFAULT_DOCUMENT_TITLE;
    cspViolations = [];
    window.addEventListener('securitypolicyviolation', onCspViolation);
  });

  afterEach(() => {
    window.removeEventListener('securitypolicyviolation', onCspViolation);
    expect(cspViolations).toHaveLength(0);
    cleanup();
    clearCsrfToken();
    window.localStorage.clear();
    vi.restoreAllMocks();
  });

  const publicCases: Array<[string, string]> = [
    ['/', 'FCAJ Da Nang'],
    ['/events', 'Browse events — FCAJ Da Nang'],
    ['/events?view=calendar', 'Event calendar — FCAJ Da Nang'],
    ['/events/ev-pub-1', 'Workshop Rust Cơ Bản — FCAJ Da Nang'],
    ['/events/ev-canc-1', '[Canceled] Hội thảo Tạm Hoãn — FCAJ Da Nang'],
    ['/events/ev-missing', 'Event not found — FCAJ Da Nang'],
    ['/resources', 'Community Resource Library — FCAJ Da Nang'],
    ['/impact', 'Community impact — FCAJ Da Nang'],
    ['/speakers/spk-1', 'Speaker: Lê Minh Khôi — FCAJ Da Nang'],
    ['/speakers/spk-missing', 'Speaker not found — FCAJ Da Nang'],
    ['/login', 'Sign in — FCAJ Da Nang'],
    ['/register', 'Sign up — FCAJ Da Nang'],
    ['/verify-email', 'Email verification — FCAJ Da Nang'],
    ['/forgot-password', 'Forgot password — FCAJ Da Nang'],
    ['/reset-password?token=secret-reset-token-123', 'Reset password — FCAJ Da Nang'],
    ['/unsubscribe?token=secret-unsub-token-456', 'Unsubscribe from notifications — FCAJ Da Nang'],
    ['/privacy', 'Privacy Policy — FCAJ Da Nang'],
    ['/terms', 'Terms of Service — FCAJ Da Nang'],
    ['/account-suspended', 'Account suspended — FCAJ Da Nang'],
    ['/definitely-not-a-route', 'Page not found — FCAJ Da Nang'],
  ];

  it.each(publicCases)('public/auth route %s sets document.title = %s without leaking tokens', async (path, expectedTitle) => {
    installFetchMock('guest');

    render(
      <MemoryRouter initialEntries={[path]}>
        <App />
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(document.title).toBe(expectedTitle);
    });
    expect(document.title).not.toContain('secret-reset-token-123');
    expect(document.title).not.toContain('secret-unsub-token-456');
  });

  const memberCases: Array<[string, string]> = [
    ['/me', 'My events — FCAJ Da Nang'],
    ['/me/events/ev-pub-1', 'Workshop Rust Cơ Bản — My events — FCAJ Da Nang'],
    ['/settings/notifications', 'Account settings — FCAJ Da Nang'],
    ['/me/email-ownership', 'Verify email ownership — FCAJ Da Nang'],
    ['/me/email-change', 'Confirm email change — FCAJ Da Nang'],
    ['/events/ev-pub-1/apply', 'Apply to speak: Workshop Rust Cơ Bản — FCAJ Da Nang'],
    ['/me/participations', 'My events — FCAJ Da Nang'],
    ['/me/participations?tab=history', 'My events — FCAJ Da Nang'],
    ['/me/participations/part-1/ticket', 'Workshop Rust Cơ Bản — My events — FCAJ Da Nang'],
    ['/me/participations/part-spk-1/ticket', 'Event ticket: Community Rust & React Sharing — FCAJ Da Nang'],
    ['/me/engagement', 'Community hub — FCAJ Da Nang'],
    ['/me/submissions/sub-1', 'Loco Framework Patterns — My submission — FCAJ Da Nang'],
  ];

  it.each(memberCases)('authenticated member route %s sets document.title = %s without leaking PII/tickets', async (path, expectedTitle) => {
    setCsrfToken('csrf-member');
    installFetchMock('user');

    render(
      <MemoryRouter initialEntries={[path]}>
        <App />
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(document.title).toBe(expectedTitle);
    });
    expect(document.title).not.toContain('member-secret-email@example.com');
    expect(document.title).not.toContain('00129C10BD63E08452AC');
    expect(document.title).not.toContain('EH1:');
  });

  const adminCases: Array<[string, string]> = [
    ['/admin/events', 'Manage events — FCAJ Da Nang'],
    ['/admin/events/new', 'Create event draft — FCAJ Da Nang'],
    ['/admin/events/ev-admin-1', 'Manage: Workshop Kiến Trúc Loco — FCAJ Da Nang'],
    ['/admin/events/ev-admin-1/edit', 'Edit: Workshop Kiến Trúc Loco — FCAJ Da Nang'],
    ['/admin/check-in', 'Event check-in — FCAJ Da Nang'],
    ['/admin/registrations', 'Attendee review queue — FCAJ Da Nang'],
    ['/admin/registrations/reg-1', 'Application: Trần Thảo Vy — FCAJ Da Nang'],
    ['/admin/review', 'Speaker review queue — FCAJ Da Nang'],
    ['/admin/submissions/sub-admin-1', 'Review speaker: Loco Framework Patterns — FCAJ Da Nang'],
    ['/admin/users', 'Manage users — FCAJ Da Nang'],
    ['/admin/users/user-target-1', 'User: Nguyễn Minh Quân — FCAJ Da Nang'],
    ['/admin/notifications', 'Email log — FCAJ Da Nang'],
    ['/admin/sponsors', 'Sponsors & partners — FCAJ Da Nang'],
    ['/admin/resources', 'Resource library management — FCAJ Da Nang'],
    ['/admin/chatops', 'ChatOps webhooks — FCAJ Da Nang'],
    ['/admin/settings', 'Settings — FCAJ Da Nang'],
    ['/admin/health', 'System health — FCAJ Da Nang'],
    ['/admin/audit-logs', 'Admin audit logs — FCAJ Da Nang'],
  ];

  it.each(adminCases)('admin route %s sets document.title = %s without leaking PII/emails', async (path, expectedTitle) => {
    setCsrfToken('csrf-admin');
    installFetchMock('admin');

    render(
      <MemoryRouter initialEntries={[path]}>
        <App />
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(document.title).toBe(expectedTitle);
    });
    expect(document.title).not.toContain('admin-secret-email@example.com');
    expect(document.title).not.toContain('target-secret-email@example.com');
  });

  it('preserves SSR event title while initial EventDetailPage fetch is pending, then updates on SPA navigation', async () => {
    const serverRenderedTitle = 'Server Rendered Event — FCAJ Da Nang';
    document.title = serverRenderedTitle;
    resetDocumentTitleTrackerForTest();

    let resolveEvent: ((res: Response) => void) | undefined;
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return jsonResp({ error: 'unauthorized', description: 'Unauthorized' }, 401);
      }
      if (url === '/api/v1/events/ev-pub-1') {
        return new Promise<Response>((res) => {
          resolveEvent = res;
        });
      }
      if (url.includes('/program')) return jsonResp(paginatedEmpty());
      return jsonResp(paginatedEmpty());
    });

    const view = render(
      <MemoryRouter initialEntries={['/events/ev-pub-1']}>
        <App />
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(resolveEvent).toBeTypeOf('function');
    });

    // Cold load must keep the server-provided title while the fetch is still pending.
    expect(document.title).toBe(serverRenderedTitle);

    await act(async () => {
      resolveEvent!(
        new Response(JSON.stringify(PUBLIC_EVENT), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        }),
      );
    });

    await waitFor(() => {
      expect(document.title).toBe('Workshop Rust Cơ Bản — FCAJ Da Nang');
    });

    // Unmount and navigate to another route on the same SPA lifecycle (no resetDocumentTitleTrackerForTest):
    view.unmount();
    render(
      <MemoryRouter initialEntries={['/events']}>
        <App />
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(document.title).toBe('Browse events — FCAJ Da Nang');
    });
  });

  it('maintains English document lang attribute across public and admin routes', async () => {
    document.documentElement.setAttribute('lang', 'en');
    installFetchMock('guest');

    const guestView = render(
      <MemoryRouter initialEntries={['/events']}>
        <App />
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(document.title).toBe('Browse events — FCAJ Da Nang');
    });
    expect(document.documentElement.getAttribute('lang')).toBe('en');
    guestView.unmount();

    setCsrfToken('csrf-admin');
    resetDocumentTitleTrackerForTest();
    installFetchMock('admin');

    render(
      <MemoryRouter initialEntries={['/admin/settings']}>
        <App />
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(document.title).toBe('Settings — FCAJ Da Nang');
    });
    expect(document.documentElement.getAttribute('lang')).toBe('en');
  });
});

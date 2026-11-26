import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AppRoutes } from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';

const FUTURE_START = new Date(Date.now() + 7 * 86_400_000).toISOString();
const FUTURE_END = new Date(Date.now() + 7 * 86_400_000 + 3 * 3_600_000).toISOString();

const INTAKE_QUESTIONS = [
  {
    id: 'q-short',
    label: 'Current team or focus',
    help_text: 'Briefly share what you work on.',
    field_type: 'short_text' as const,
    options: [],
    is_required: true,
    display_order: 0,
  },
  {
    id: 'q-single',
    label: 'Primary interest',
    help_text: null,
    field_type: 'single_select' as const,
    options: ['Cloud', 'Rust'],
    is_required: true,
    display_order: 1,
  },
  {
    id: 'q-multi',
    label: 'Topics to explore',
    help_text: null,
    field_type: 'multi_select' as const,
    options: ['Containers', 'Security'],
    is_required: false,
    display_order: 2,
  },
  {
    id: 'q-bool',
    label: 'I agree to follow the community code of conduct',
    help_text: null,
    field_type: 'boolean' as const,
    options: [],
    is_required: true,
    display_order: 3,
  },
];

function makePublicEvent(questions = INTAKE_QUESTIONS) {
  return {
    id: 'ev-intake-1',
    title: 'Systems Builders Meetup',
    description: 'Deep dives and architecture discussions.',
    selection_criteria_note: null,
    status: 'published',
    starts_at: FUTURE_START,
    ends_at: FUTURE_END,
    timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'in_person', venue_name: 'Hall B', venue_address: null, online_url: null },
    capacity: 60,
    registered_count: 10,
    seats_remaining: 50,
    registration_opens_at: null,
    registration_closes_at: FUTURE_START,
    registration_window: { is_open: true, opens_at: null, closes_at: FUTURE_START, reason: 'open' },
    speaker_application_window: {
      is_open: true,
      closes_at: FUTURE_START,
      max_speakers: 4,
      approved_speaker_count: 0,
      reason: 'open',
    },
    speaker_materials_closes_at: null,
    max_speakers: 4,
    approved_speaker_count: 0,
    banner_version: '0',
    banner: null,
    published_at: '2026-10-01T00:00:00Z',
    cancelled_at: null,
    cancellation_reason: null,
    has_recap: false,
    has_recording: false,
    recap_markdown: null,
    recording_url: null,
    intake_questions: questions,
    created_at: '2026-09-15T00:00:00Z',
    updated_at: '2026-10-02T00:00:00Z',
    viewer: null,
  };
}

describe('Finding 29: Custom Intake Questions UI', () => {
  beforeEach(() => {
    clearCsrfToken();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearCsrfToken();
    cleanup();
  });

  it('builds, duplicates archived, and saves intake questions in AdminEventDetailPage', async () => {
    setCsrfToken('csrf-admin');
    const putPayloads: Array<Record<string, unknown>> = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'u-admin',
            email: 'admin@example.com',
            name: 'Global Admin',
            role: 'admin',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/events/ev-intake-1') {
        return new Response(
          JSON.stringify({
            ...makePublicEvent([]),
            venue_capacity_limit: 80,
            stale_pending_count: 0,
            pending_application_count: 0,
            finalized_at: null,
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/events/ev-intake-1/intake-questions' && (!init?.method || init.method === 'GET')) {
        return new Response(
          JSON.stringify({
            event_id: 'ev-intake-1',
            max_active_questions: 10,
            active: [
              {
                id: 'q-existing-1',
                label: 'Current team',
                help_text: null,
                field_type: 'short_text',
                options: [],
                is_required: true,
                display_order: 0,
                status: 'active',
                answer_count: 3,
                can_change_type: false,
                created_at: '2026-10-01T00:00:00Z',
                updated_at: '2026-10-01T00:00:00Z',
              },
            ],
            archived: [
              {
                id: 'q-arch-1',
                label: 'Dietary preference',
                help_text: null,
                field_type: 'short_text',
                options: [],
                is_required: false,
                display_order: 0,
                status: 'archived',
                answer_count: 1,
                can_change_type: false,
                created_at: '2026-09-01T00:00:00Z',
                updated_at: '2026-09-10T00:00:00Z',
              },
            ],
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/events/ev-intake-1/intake-questions' && init?.method === 'PUT') {
        const body = JSON.parse(String(init.body ?? '{}')) as Record<string, unknown>;
        putPayloads.push(body);
        return new Response(
          JSON.stringify({
            event_id: 'ev-intake-1',
            max_active_questions: 10,
            active: [
              {
                id: 'q-existing-1',
                label: 'Current team',
                help_text: null,
                field_type: 'short_text',
                options: [],
                is_required: true,
                display_order: 0,
                status: 'active',
                answer_count: 3,
                can_change_type: false,
                created_at: '2026-10-01T00:00:00Z',
                updated_at: '2026-10-01T00:00:00Z',
              },
              {
                id: 'q-new-1',
                label: 'Dietary preference',
                help_text: null,
                field_type: 'short_text',
                options: [],
                is_required: false,
                display_order: 1,
                status: 'active',
                answer_count: 0,
                can_change_type: true,
                created_at: '2026-10-02T00:00:00Z',
                updated_at: '2026-10-02T00:00:00Z',
              },
            ],
            archived: [],
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-intake-1/attendees')) {
        return new Response(
          JSON.stringify({
            data: [],
            meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
            summary: { registered: 0, pending: 0, rejected: 0, cancelled: 0, revoked: 0, stale_pending_count: 0 },
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-intake-1/speaker-submissions')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-intake-1/notifications')) {
        return new Response(JSON.stringify({ total_sent: 0, total_failed: 0 }), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/events/ev-intake-1?tab=intake']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText(/3 responses/i)).toBeInTheDocument();
    expect(screen.getByText(/Dietary preference/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Duplicate as new/i }));
    fireEvent.click(screen.getByRole('button', { name: /Save questions/i }));

    await waitFor(() => expect(putPayloads).toHaveLength(1));
    expect(putPayloads[0]).toEqual({
      questions: [
        {
          id: 'q-existing-1',
          label: 'Current team',
          help_text: null,
          field_type: 'short_text',
          options: [],
          is_required: true,
        },
        {
          id: null,
          label: 'Dietary preference',
          help_text: null,
          field_type: 'short_text',
          options: [],
          is_required: false,
        },
      ],
    });
    expect(await screen.findByText(/Intake questions updated/i)).toBeInTheDocument();
  });

  it('submits custom intake answers in RegistrationApplicationModal and preserves reason on invalid_intake_questions', async () => {
    setCsrfToken('csrf-member');
    let attempt = 0;
    const submittedPayloads: Array<Record<string, unknown>> = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'u-mem',
            email: 'member@example.com',
            name: 'An Tran',
            role: 'user',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-intake-1') {
        return new Response(JSON.stringify(makePublicEvent()), { status: 200 });
      }
      if (url.startsWith('/api/v1/events/ev-intake-1/program')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-intake-1/agenda') {
        return new Response(JSON.stringify({ data: [] }), { status: 200 });
      }
      if (url.startsWith('/api/v1/me/registrations')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 1, total_items: 0, total_pages: 1 } }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-intake-1/registrations' && init?.method === 'POST') {
        attempt += 1;
        const body = JSON.parse(String(init.body ?? '{}')) as Record<string, unknown>;
        submittedPayloads.push(body);
        if (attempt === 1) {
          return new Response(
            JSON.stringify({ error: 'invalid_intake_questions', description: 'Questions changed.' }),
            { status: 422 },
          );
        }
        return new Response(
          JSON.stringify({
            id: 'reg-new',
            status: 'pending',
            effective_status: 'pending',
            applied_at: '2026-10-02T00:00:00Z',
            registered_at: null,
            cancelled_at: null,
            can_cancel_until: null,
            checked_in_at: null,
            closed_reason: null,
            application: null,
            event: {
              id: 'ev-intake-1',
              title: 'Systems Builders Meetup',
              status: 'published',
              starts_at: FUTURE_START,
              ends_at: FUTURE_END,
            },
          }),
          { status: 201 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/events/ev-intake-1']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    const registerBtns = await screen.findAllByRole('button', { name: /Register to attend/i });
    fireEvent.click(registerBtns[0]);

    const reasonInput = await screen.findByLabelText(/Reason for attending/i);
    fireEvent.change(reasonInput, {
      target: { value: 'I want to learn scalable systems patterns with peers.' },
    });
    fireEvent.change(screen.getByLabelText(/Current team or focus/i), {
      target: { value: 'Platform Infrastructure' },
    });
    fireEvent.change(screen.getByLabelText(/Primary interest/i), {
      target: { value: 'Rust' },
    });
    fireEvent.click(screen.getByLabelText(/Containers/i));
    fireEvent.click(screen.getByLabelText(/I agree to follow the community code of conduct/i));

    fireEvent.click(screen.getByRole('button', { name: /Submit registration/i }));
    await waitFor(() => expect(submittedPayloads).toHaveLength(1));

    // On 422 invalid_intake_questions, modal remains open with typed reason preserved!
    expect(screen.getByLabelText(/Reason for attending/i)).toHaveValue(
      'I want to learn scalable systems patterns with peers.',
    );

    // Retry submit succeeds cleanly
    fireEvent.click(screen.getByRole('button', { name: /Submit registration/i }));
    await waitFor(() => expect(submittedPayloads).toHaveLength(2));
    expect(submittedPayloads[1]).toEqual({
      reason: 'I want to learn scalable systems patterns with peers.',
      answers: [
        { question_id: 'q-short', value: 'Platform Infrastructure' },
        { question_id: 'q-single', value: 'Rust' },
        { question_id: 'q-multi', value: ['Containers'] },
        { question_id: 'q-bool', value: true },
      ],
    });
  });

  it('displays custom intake responses in AdminRegistrationDetailPage', async () => {
    setCsrfToken('csrf-admin');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'u-admin',
            email: 'admin@example.com',
            name: 'Global Admin',
            role: 'admin',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/registrations/reg-intake-1') {
        return new Response(
          JSON.stringify({
            id: 'reg-intake-1',
            status: 'pending',
            effective_status: 'pending',
            pending_age_seconds: 120,
            applied_at: '2026-10-02T00:00:00Z',
            registered_at: null,
            cancelled_at: null,
            applicant: {
              id: 'u-mem',
              name: 'An Tran',
              email: 'member@example.com',
              status: 'active',
              occupation_status: 'working',
              school_name: null,
              job_title: 'Engineer',
              company_name: 'FCAJ',
              cloud_experience_band: '1_3',
              linkedin_url: null,
              facebook_url: null,
            },
            applicant_attendance: {
              checked_in_count: 1,
              tracked_completed_registered_count: 1,
              no_show_count: 0,
              cancelled_after_approval: 0,
              admin_revoked: 0,
            },
            event: {
              id: 'ev-intake-1',
              title: 'Systems Builders Meetup',
              status: 'published',
              starts_at: FUTURE_START,
              capacity: 60,
              registered_count: 10,
              seats_remaining: 50,
            },
            application: {
              reason: 'Learning distributed tracing and runtime performance.',
              answers: [
                {
                  question_id: 'q-1',
                  label: 'Dietary preference',
                  field_type: 'short_text',
                  is_required: false,
                  status: 'archived',
                  value: 'Vegetarian',
                },
              ],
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
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/registrations/reg-intake-1']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Dietary preference')).toBeInTheDocument();
    expect(screen.getByText('Vegetarian')).toBeInTheDocument();
    expect(screen.getByText(/Archived question/i)).toBeInTheDocument();
  });
});

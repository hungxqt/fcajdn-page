import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { AdminEventDetailView } from '../../pages/admin/event-detail/AdminEventDetailView';
import type { AdminEventDetailModel } from '../../pages/admin/event-detail/useAdminEventDetail';
import type {
  AdminEventLabChecklistView,
  AdminEventView,
  LabChecklistTemplateView,
  UserView,
} from '../../types/api';
import { AdminEventLabChecklistTab } from './AdminEventLabChecklistTab';

beforeEach(() => {
  setCsrfToken('csrf-admin');
});

afterEach(() => {
  cleanup();
  clearCsrfToken();
  vi.restoreAllMocks();
});

function makeOverview(): AdminEventLabChecklistView {
  return {
    event_id: 'ev-1',
    total_items: 2,
    required_items: 1,
    total_estimated_minutes: 25,
    readiness: {
      confirmed_attendee_count: 10,
      fully_ready_count: 6,
      fully_ready_pct: 60.0,
      started_count: 8,
      not_started_count: 2,
      items: [
        {
          id: 'item-1',
          source_template_id: null,
          title: 'Install AWS SAM CLI',
          description: 'Verify `sam --version`',
          category: 'cli_tools',
          resource_url: 'https://docs.aws.amazon.com/serverless-application-model',
          resource_label: 'SAM CLI guide',
          estimated_minutes: 15,
          is_required: true,
          display_order: 0,
          completed_count: 6,
          completed_pct: 60.0,
        },
        {
          id: 'item-2',
          source_template_id: null,
          title: 'Clone lab repository',
          description: null,
          category: 'repository',
          resource_url: null,
          resource_label: null,
          estimated_minutes: 10,
          is_required: false,
          display_order: 1,
          completed_count: 8,
          completed_pct: 80.0,
        },
      ],
    },
  };
}

function makeTemplate(): LabChecklistTemplateView {
  return {
    id: 'tpl-1',
    name: 'Serverless Standard',
    description: 'AWS CLI + SAM + Node 22',
    status: 'active',
    item_count: 1,
    items: [
      {
        id: 'tpl-item-1',
        title: 'Install Node 22 LTS',
        description: null,
        category: 'cli_tools',
        resource_url: 'https://nodejs.org',
        resource_label: 'Node.js',
        estimated_minutes: 10,
        is_required: true,
        display_order: 0,
      },
    ],
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
  };
}

function makeAdminEvent(staffRole: 'co_organizer' | 'check_in_staff' | null = null): AdminEventView {
  return {
    id: 'ev-admin-1',
    title: 'Serverless Workshop',
    description: 'Workshop description',
    selection_criteria_note: null,
    status: 'published',
    starts_at: '2027-01-10T02:00:00Z',
    ends_at: '2027-01-10T06:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'in_person', venue_name: 'Hall A', venue_address: 'Da Nang', online_url: null },
    capacity: 50,
    registered_count: 10,
    seats_remaining: 40,
    registration_opens_at: null,
    registration_closes_at: null,
    registration_window: { is_open: true, opens_at: null, closes_at: null },
    speaker_application_window: { enabled: false, is_open: false, closes_at: null },
    speaker_materials_closes_at: null,
    max_speakers: null,
    approved_speaker_count: 0,
    banner_version: '0',
    banner: null,
    published_at: '2026-12-01T00:00:00Z',
    cancelled_at: null,
    cancellation_reason: null,
    has_recap: false,
    has_recording: false,
    recap_markdown: null,
    recording_url: null,
    series: null,
    topic_tags: [],
    qa_enabled: true,
    qa_require_check_in: false,
    intake_questions: [],
    venue_capacity_limit: 50,
    stale_pending_count: 0,
    pending_application_count: 0,
    finalized_at: null,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
    viewer: {
      participation: null,
      attendee_participation: null,
      speaker_participation: null,
      co_speaker_participation: null,
      self_service_restricted: false,
      restriction: null,
      can_manage: true,
      staff_role: staffRole,
    },
  } as unknown as AdminEventView;
}

describe('AdminEventLabChecklistTab', () => {
  it('renders readiness KPI metrics, per-item <progress> bars, saves declarative items, and applies a template', async () => {
    const overview = makeOverview();
    const afterSave = makeOverview();
    afterSave.readiness.items[0].title = 'Install AWS SAM CLI v1.120+';
    const afterApply = makeOverview();
    afterApply.total_items = 3;
    afterApply.required_items = 2;

    const calls: Array<{ method: string; url: string; body: unknown }> = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = new URL(String(input), 'http://localhost');
      const method = init?.method ?? 'GET';
      const body = typeof init?.body === 'string' ? JSON.parse(init.body) : null;
      calls.push({ method, url: url.pathname, body });

      if (url.pathname === '/api/v1/admin/events/ev-1/lab-checklist' && method === 'GET') {
        return Response.json(overview);
      }
      if (url.pathname === '/api/v1/admin/events/ev-1/lab-checklist' && method === 'PUT') {
        return Response.json(afterSave);
      }
      if (url.pathname === '/api/v1/admin/lab-checklist-templates' && method === 'GET') {
        return Response.json({ data: [makeTemplate()] });
      }
      if (url.pathname === '/api/v1/admin/events/ev-1/lab-checklist/apply-template') {
        return Response.json(afterApply);
      }
      return Response.json({ error: 'not_found' }, { status: 404 });
    });

    const { container } = render(
      <MemoryRouter>
        <AdminEventLabChecklistTab eventId="ev-1" eventStatus="published" isGlobalAdmin />
      </MemoryRouter>,
    );

    expect(await screen.findByText('Attendee lab readiness')).toBeInTheDocument();
    expect(screen.getByText('(60%)')).toBeInTheDocument();
    expect(screen.getByText('6 / 10 (60%)')).toBeInTheDocument();
    expect(container.querySelectorAll('progress')).toHaveLength(2);
    const nonRadixStyled = Array.from(container.querySelectorAll('[style]')).filter(
      (el) =>
        !(el.tagName === 'INPUT' && el.getAttribute('aria-hidden') === 'true') &&
        !el.closest('[data-slot="checkbox"]'),
    );
    expect(nonRadixStyled).toHaveLength(0);

    const firstTitle = screen.getAllByLabelText(/Step title/i)[0] as HTMLInputElement;
    fireEvent.change(firstTitle, { target: { value: 'Install AWS SAM CLI v1.120+' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save lab checklist' }));

    await waitFor(() =>
      expect(calls.some((c) => c.method === 'PUT' && c.url.endsWith('/lab-checklist'))).toBe(true),
    );
    const putCall = calls.find((c) => c.method === 'PUT' && c.url.endsWith('/lab-checklist'))!;
    expect((putCall.body as { items: Array<{ id: string }> }).items[0].id).toBe('item-1');

    fireEvent.click(screen.getByRole('button', { name: 'Apply template' }));
    expect(await screen.findByText('Serverless Standard')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Append to event' }));

    await waitFor(() =>
      expect(calls.some((c) => c.url.endsWith('/apply-template'))).toBe(true),
    );
  });

  it('exposes the Lab checklist tab to global admin and co_organizer, never to check_in_staff', () => {
    const buildModel = (role: 'admin' | 'user', staffRole: 'co_organizer' | 'check_in_staff' | null) =>
      ({
        user: { id: 'u-1', role } as UserView,
        event: makeAdminEvent(staffRole),
        loading: false,
        error: null,
        nowMs: Date.now(),
        activeTab: 'attendees',
        selectTab: vi.fn(),
        attendeeStatusFilter: 'all',
        setAttendeeStatusFilter: vi.fn(),
        attendeeReconfirmationFilter: '',
        setAttendeeReconfirmationFilter: vi.fn(),
        attendeeStaleOnly: false,
        setAttendeeStaleOnly: vi.fn(),
        attendeeSearchInput: '',
        setAttendeeSearchInput: vi.fn(),
        attendeeSort: '-applied_at',
        setAttendeeSort: vi.fn(),
        setAttendeePage: vi.fn(),
        attendees: null,
        attendeesLoading: false,
        loadAttendees: vi.fn(),
        loadEvent: vi.fn(),
        csvInclude: 'confirmed',
        setCsvInclude: vi.fn(),
        exportingCsv: false,
        submissions: null,
        subsLoading: false,
        setSubPage: vi.fn(),
        notifSummary: null,
        publishOpen: false,
        setPublishOpen: vi.fn(),
        cancelOpen: false,
        setCancelOpen: vi.fn(),
        cancelReason: '',
        setCancelReason: vi.fn(),
        deleteOpen: false,
        setDeleteOpen: vi.fn(),
        deleteError: null,
        setDeleteError: vi.fn(),
        cloneOpen: false,
        setCloneOpen: vi.fn(),
        manualEmailOpen: false,
        setManualEmailOpen: vi.fn(),
        busyAction: false,
        actionError: null,
        actionSuccess: null,
        setActionError: vi.fn(),
        setActionSuccess: vi.fn(),
        handleExportCsv: vi.fn(),
        handlePublish: vi.fn(),
        handleCancelEvent: vi.fn(),
        handleDeleteDraft: vi.fn(),
        refreshAfterBatchReview: vi.fn(),
      }) as unknown as AdminEventDetailModel;

    const { rerender } = render(
      <MemoryRouter>
        <AdminEventDetailView model={buildModel('admin', null)} />
      </MemoryRouter>,
    );
    expect(screen.getByRole('tab', { name: 'Lab checklist' })).toBeInTheDocument();

    rerender(
      <MemoryRouter>
        <AdminEventDetailView model={buildModel('user', 'co_organizer')} />
      </MemoryRouter>,
    );
    expect(screen.getByRole('tab', { name: 'Lab checklist' })).toBeInTheDocument();

    rerender(
      <MemoryRouter>
        <AdminEventDetailView model={buildModel('user', 'check_in_staff')} />
      </MemoryRouter>,
    );
    expect(screen.queryByRole('tab', { name: 'Lab checklist' })).toBeNull();
  });
});

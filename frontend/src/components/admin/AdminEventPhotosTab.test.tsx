import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { AdminEventPhotosTab } from './AdminEventPhotosTab';
import { AdminEventDetailView } from '../../pages/admin/event-detail/AdminEventDetailView';
import type { AdminEventDetailModel } from '../../pages/admin/event-detail/useAdminEventDetail';
import type {
  AdminEventPhotoView,
  AdminEventPhotosOverviewView,
  AdminEventView,
  AdminPhotoTakedownListView,
  UserView,
} from '../../types/api';

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function makeAdminEvent(staffRole: 'co_organizer' | 'check_in_staff' | null = null): AdminEventView {
  return {
    id: 'ev-admin-1',
    title: 'Da Nang Cloud Meetup',
    description: 'Description',
    selection_criteria_note: null,
    status: 'completed',
    starts_at: '2026-10-01T10:00:00Z',
    ends_at: '2026-10-01T12:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'in_person', venue_name: 'Hall A', venue_address: 'Da Nang', online_url: null },
    capacity: 100,
    registered_count: 50,
    seats_remaining: 50,
    registration_opens_at: null,
    registration_closes_at: null,
    registration_window: { is_open: false, opens_at: null, closes_at: null },
    speaker_application_window: { enabled: false, is_open: false, closes_at: null },
    speaker_materials_closes_at: null,
    max_speakers: null,
    approved_speaker_count: 0,
    banner_version: '0',
    banner: null,
    published_at: '2026-09-01T00:00:00Z',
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
    venue_capacity_limit: 100,
    stale_pending_count: 0,
    pending_application_count: 0,
    finalized_at: null,
    created_at: '2026-09-01T00:00:00Z',
    updated_at: '2026-10-02T00:00:00Z',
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

function makePhoto(id: string, order: number, pendingTakedownCount = 0): AdminEventPhotoView {
  return {
    id,
    upload_attempt_id: `att-${id}`,
    caption: `Caption ${id}`,
    alt_text: `Alt ${id}`,
    display_order: order,
    is_featured: order === 0,
    is_cover: order === 0,
    thumb_url: `/api/v1/events/ev-admin-1/photos/${id}/thumb`,
    full_url: `/api/v1/events/ev-admin-1/photos/${id}/full`,
    thumb_width: 640,
    thumb_height: 480,
    thumb_size_bytes: 12000,
    full_width: 1920,
    full_height: 1440,
    full_size_bytes: 95000,
    pending_takedown_count: pendingTakedownCount,
    created_at: '2026-10-02T10:00:00Z',
    updated_at: '2026-10-02T10:00:00Z',
  };
}

describe('AdminEventPhotosTab & role visibility', () => {
  beforeEach(() => {
    setCsrfToken('csrf-admin-photos');
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  it('bounds concurrent batch uploads to 2, rejects invalid files client-side, and preserves Upload-Attempt-ID on retry', async () => {
    const overview: AdminEventPhotosOverviewView = {
      event_id: 'ev-admin-1',
      album: {
        visibility: 'hidden',
        cover_photo_id: 'p-1',
        album_note: null,
        photographer_credit: null,
        published_at: null,
      },
      items: [makePhoto('p-1', 0, 1), makePhoto('p-2', 1, 0)],
      active_count: 2,
      max_photos_per_event: 120,
      pending_takedown_count: 1,
      can_upload: true,
    };

    const takedowns: AdminPhotoTakedownListView = {
      items: [
        {
          id: 'td-1',
          event_id: 'ev-admin-1',
          photo_id: 'p-1',
          photo_thumb_url: '/api/v1/events/ev-admin-1/photos/p-1/thumb',
          photo_caption: 'Caption p-1',
          photo_status: 'active',
          requester_user_id: 'u-1',
          requester_name: 'Hung Nguyen',
          reason: 'Please remove my portrait from the gallery.',
          status: 'pending',
          resolution_note: null,
          resolved_by_user_id: null,
          resolved_at: null,
          created_at: '2026-10-02T11:00:00Z',
          updated_at: '2026-10-02T11:00:00Z',
        },
      ],
      page: 1,
      page_size: 20,
      total: 1,
      pending_count: 1,
    };

    let activeUploads = 0;
    let peakConcurrentUploads = 0;
    const attemptsSeenByFilename: Record<string, string[]> = {};
    let failFirstPhoto3 = true;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/admin/events/ev-admin-1/photos' && (!init?.method || init.method === 'GET')) {
        return jsonResponse(overview);
      }
      if (url.startsWith('/api/v1/admin/events/ev-admin-1/photo-takedown-requests') && (!init?.method || init.method === 'GET')) {
        return jsonResponse(takedowns);
      }
      if (url === '/api/v1/admin/events/ev-admin-1/photos' && init?.method === 'POST') {
        const hdrs = (init.headers ?? {}) as Record<string, string>;
        const attemptId = hdrs['Upload-Attempt-ID'] || 'missing';
        const formData = init.body as FormData;
        const uploadedFile = formData.get('file') as File;
        attemptsSeenByFilename[uploadedFile.name] = [
          ...(attemptsSeenByFilename[uploadedFile.name] ?? []),
          attemptId,
        ];

        activeUploads += 1;
        peakConcurrentUploads = Math.max(peakConcurrentUploads, activeUploads);
        await new Promise((r) => setTimeout(r, 20));
        activeUploads -= 1;

        if (uploadedFile.name === 'shot-3.png' && failFirstPhoto3) {
          failFirstPhoto3 = false;
          return jsonResponse({ error: 'service_unavailable', description: 'Try again' }, 503);
        }
        const createdId = `up-${uploadedFile.name}`;
        return jsonResponse(makePhoto(createdId, 2), 201);
      }
      if (url === '/api/v1/admin/events/ev-admin-1/photo-takedown-requests/td-1/resolve') {
        takedowns.items[0].status = 'approved_removed';
        takedowns.pending_count = 0;
        overview.items = overview.items.filter((i) => i.id !== 'p-1');
        overview.active_count = overview.items.length;
        overview.pending_takedown_count = 0;
        return jsonResponse(takedowns.items[0]);
      }
      return jsonResponse({}, 404);
    });

    const { container } = render(<AdminEventPhotosTab event={makeAdminEvent(null)} />);

    await screen.findByText('Album settings');

    const fileInput = container.querySelector('input[type="file"]') as HTMLInputElement;
    expect(fileInput).toBeTruthy();

    const invalidType = new File([new Uint8Array([1, 2, 3])], 'notes.txt', { type: 'text/plain' });
    const hugeFile = new File([new Uint8Array(16)], 'huge.jpg', { type: 'image/jpeg' });
    Object.defineProperty(hugeFile, 'size', { value: 11 * 1024 * 1024 });

    const valid1 = new File([new Uint8Array([1, 2, 3])], 'shot-1.png', { type: 'image/png' });
    const valid2 = new File([new Uint8Array([1, 2, 3])], 'shot-2.png', { type: 'image/png' });
    const valid3 = new File([new Uint8Array([1, 2, 3])], 'shot-3.png', { type: 'image/png' });

    fireEvent.change(fileInput, {
      target: { files: [invalidType, hugeFile, valid1, valid2, valid3] },
    });

    expect(screen.getByText('Only JPEG, PNG, or WebP images are supported.')).toBeInTheDocument();
    expect(screen.getByText('File exceeds the 10 MiB upload limit.')).toBeInTheDocument();

    const retryBtn = await screen.findByRole(
      'button',
      { name: /Retry failed \(1\)/i },
      { timeout: 5000 },
    );
    expect(peakConcurrentUploads).toBeLessThanOrEqual(2);

    const firstAttemptForShot3 = attemptsSeenByFilename['shot-3.png']?.[0];
    expect(firstAttemptForShot3).toBeTruthy();

    fireEvent.click(retryBtn);
    await waitFor(() => {
      expect(attemptsSeenByFilename['shot-3.png']?.length).toBe(2);
    });
    expect(attemptsSeenByFilename['shot-3.png'][1]).toBe(firstAttemptForShot3);

    // Resolve pending takedown request cleanly
    const approveBtn = await screen.findByRole('button', { name: /Approve & remove/i });
    fireEvent.click(approveBtn);
    await screen.findByText(/Removal request approved/i);
    expect(container.querySelectorAll('[style]').length).toBe(0);
  });

  it('exposes Photos tab to admin & co_organizer, hides it from check_in_staff', () => {
    const buildModel = (role: 'admin' | 'user', staffRole: 'co_organizer' | 'check_in_staff' | null): AdminEventDetailModel =>
      ({
        event: makeAdminEvent(staffRole),
        user: { id: 'u', email: 'a@b.c', name: 'User', role } as UserView,
        nowMs: Date.now(),
        activeTab: 'attendees',
        setActiveTab: vi.fn(),
        attendeeStatus: 'registered',
        setAttendeeStatus: vi.fn(),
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
    expect(screen.getByRole('tab', { name: 'Photos' })).toBeInTheDocument();

    rerender(
      <MemoryRouter>
        <AdminEventDetailView model={buildModel('user', 'co_organizer')} />
      </MemoryRouter>,
    );
    expect(screen.getByRole('tab', { name: 'Photos' })).toBeInTheDocument();

    rerender(
      <MemoryRouter>
        <AdminEventDetailView model={buildModel('user', 'check_in_staff')} />
      </MemoryRouter>,
    );
    expect(screen.queryByRole('tab', { name: 'Photos' })).toBeNull();
  });
});

import { afterEach, describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import type { EventSummaryView, EventView, ListResponse, ViewerParticipationView } from '../../types/api';
import { HomePage } from './HomePage';

vi.mock('../../context/AuthContext', () => ({ useAuth: () => ({ user: { id: 'u1', role: 'user' } }) }));

function event(over: Partial<EventSummaryView> = {}): EventSummaryView {
  return {
    id: 'event-1', title: 'Cloud Day', status: 'published',
    starts_at: '2026-12-20T02:00:00Z', ends_at: '2026-12-20T04:00:00Z', timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'in_person', venue_name: 'Hall A', venue_address: 'Da Nang', online_url: null },
    capacity: 100, registered_count: null, seats_remaining: null, registration_opens_at: null, registration_closes_at: null,
    registration_window: { opens_at: null, closes_at: null, is_open: true },
    speaker_application_window: { enabled: false, closes_at: null, is_open: false },
    speaker_materials_closes_at: null, max_speakers: null, approved_speaker_count: 0,
    banner_version: '0', banner: null,
    published_at: '2026-11-01T00:00:00Z', cancelled_at: null, cancellation_reason: null,
    has_recap: false, has_recording: false,
    series: null, topic_tags: [],
    created_at: '2026-11-01T00:00:00Z', updated_at: '2026-11-01T00:00:00Z',
    ...over,
  };
}

function mockApi(featured: EventSummaryView, viewer: EventView['viewer']) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
    const url = String(input);
    if (url.includes('/api/v1/community-partners')) return new Response(JSON.stringify({ data: [] }), { status: 200 });
    if (url.includes('/api/v1/me/')) return new Response(JSON.stringify({ data: [], meta: { page: 1, page_size: 100, total_pages: 0, total_items: 0 } }), { status: 200 });
    if (url.includes('/api/v1/events/event-1')) return new Response(JSON.stringify({ ...featured, viewer }), { status: 200 });
    const list: ListResponse<EventSummaryView> = { data: [featured], meta: { page: 1, page_size: 4, total_pages: 1, total_items: 1 } };
    return new Response(JSON.stringify(list), { status: 200 });
  });
}

const attendee = (status: ViewerParticipationView['status']): EventView['viewer'] => ({
  participation: null,
  can_manage: false,
  staff_role: null,
  self_service_restricted: false,
  restriction: null,
  speaker_participation: null,
  co_speaker_participation: null,
  attendee_participation: {
    type: 'attendee',
    status,
    effective_status: status,
    participation_id: 'part-1',
    checked_in: false,
    registration_id: 'r1',
    submission_id: null,
    reconfirmation_status: 'not_requested',
    reconfirmation_requested_at: null,
    reconfirmation_responded_at: null,
    reconfirmation_open_at: null,
    reconfirmation_auto_release_deadline_at: null,
    can_reconfirm: false,
  },
});

afterEach(() => vi.restoreAllMocks());

describe('HomePage featured card for a signed-in member', () => {
  it('replaces Register now with View ticket once the member is registered', async () => {
    const fetchMock = mockApi(event(), attendee('registered'));
    render(<MemoryRouter><HomePage /></MemoryRouter>);
    await waitFor(() => expect(screen.getByRole('link', { name: 'View ticket' })).toHaveAttribute('href', '/events/event-1'));
    expect(screen.queryByRole('link', { name: 'Register now' })).toBeNull();
    expect(fetchMock.mock.calls.some(([url]) => String(url).includes('/api/v1/events/event-1'))).toBe(true);
  });

  it('shows View registration while the application is pending', async () => {
    mockApi(event(), attendee('pending'));
    render(<MemoryRouter><HomePage /></MemoryRouter>);
    expect(await screen.findByRole('link', { name: 'View registration' })).toBeInTheDocument();
  });

  it('keeps Register now for a member with no application while applications are open', async () => {
    mockApi(event(), {
      participation: null,
      attendee_participation: null,
      speaker_participation: null,
      co_speaker_participation: null,
      self_service_restricted: false,
      restriction: null,
      can_manage: false,
      staff_role: null,
    });
    render(<MemoryRouter><HomePage /></MemoryRouter>);
    expect(await screen.findByRole('link', { name: 'Register now' })).toBeInTheDocument();
  });

  it('shows View event, not Register now, when applications are closed', async () => {
    mockApi(event({ registration_window: { opens_at: null, closes_at: null, is_open: false } }), {
      participation: null,
      attendee_participation: null,
      speaker_participation: null,
      co_speaker_participation: null,
      self_service_restricted: false,
      restriction: null,
      can_manage: false,
      staff_role: null,
    });
    render(<MemoryRouter><HomePage /></MemoryRouter>);
    expect(await screen.findByRole('link', { name: 'View event' })).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Register now' })).toBeNull();
  });
});

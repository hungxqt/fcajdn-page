import { afterEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import type { EventSummaryView, ListResponse } from '../../types/api';
import { EventsDiscoveryPage } from '../../pages/public/EventsDiscoveryPage';

vi.mock('../../components/events/EventsCalendar', () => ({
  EventsCalendar: ({ cfpOnly, period }: { cfpOnly?: boolean; period: string }) => (
    <div data-testid="events-calendar" data-cfp-only={String(Boolean(cfpOnly))} data-period={period}>
      Lịch sự kiện
    </div>
  ),
}));

function makeEvent(overrides: Partial<EventSummaryView> = {}): EventSummaryView {
  return {
    id: 'event-1',
    title: 'Cloud Day Đà Nẵng',
    status: 'published',
    starts_at: '2026-12-20T02:00:00Z',
    ends_at: '2026-12-20T04:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'in_person', venue_name: 'Hội trường A', venue_address: 'Đà Nẵng', online_url: null },
    capacity: 100,
    registered_count: 60,
    seats_remaining: 40,
    registration_closes_at: null,
    cancellation_deadline: null,
    registration_window: { closes_at: null, is_open: true, waitlist_available: false },
    speaker_application_window: { enabled: false, closes_at: null, is_open: false },
    speaker_materials_closes_at: null,
    max_speakers: null,
    approved_speaker_count: 0,
    published_at: '2026-11-01T00:00:00Z',
    cancelled_at: null,
    cancellation_reason: null,
    created_at: '2026-11-01T00:00:00Z',
    updated_at: '2026-11-01T00:00:00Z',
    ...overrides,
  };
}

function LocationProbe() {
  return <output data-testid="location">{useLocation().search}</output>;
}

function response(events: EventSummaryView[]): Response {
  return new Response(JSON.stringify({
    data: events,
    meta: { page: 1, page_size: 100, total_pages: 1, total_items: events.length },
  } satisfies ListResponse<EventSummaryView>), { status: 200 });
}

afterEach(() => vi.restoreAllMocks());

describe('EventsDiscoveryPage', () => {
  it('loads the upcoming page at page_size 100 and filters the loaded events client-side', async () => {
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockResolvedValue(response([
      makeEvent(),
      makeEvent({ id: 'online', title: 'Serverless Online', location: { type: 'online', venue_name: null, venue_address: null, online_url: null }, seats_remaining: 0 }),
    ]));

    render(<MemoryRouter initialEntries={['/events']}><Routes><Route path="/events" element={<EventsDiscoveryPage />} /></Routes></MemoryRouter>);
    expect(await screen.findByText('Cloud Day Đà Nẵng')).toBeInTheDocument();
    const url = new URL(String(fetchMock.mock.calls[0]?.[0]), 'http://localhost');
    expect(url.searchParams.get('status')).toBe('published');
    expect(url.searchParams.get('page_size')).toBe('100');

    fireEvent.change(screen.getByPlaceholderText('Tìm theo tên hoặc địa điểm…'), { target: { value: 'serverless' } });
    expect(screen.queryByText('Cloud Day Đà Nẵng')).not.toBeInTheDocument();
    expect(screen.getByText('Serverless Online')).toBeInTheDocument();
    expect(fetchMock).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole('button', { name: 'Trực tiếp' }));
    expect(screen.getByText('Không có sự kiện phù hợp.')).toBeInTheDocument();
  });

  it('maps CFP and past tabs to the specified API statuses', async () => {
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockResolvedValue(response([
      makeEvent({ speaker_application_window: { enabled: true, closes_at: '2026-12-01T00:00:00Z', is_open: true } }),
    ]));
    render(<MemoryRouter initialEntries={['/events']}><Routes><Route path="/events" element={<><EventsDiscoveryPage /><LocationProbe /></>} /></Routes></MemoryRouter>);
    await screen.findByText('Cloud Day Đà Nẵng');

    fireEvent.click(screen.getByRole('button', { name: 'Mở CFP' }));
    await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(2));
    expect(new URL(String(fetchMock.mock.calls[1]?.[0]), 'http://localhost').searchParams.get('status')).toBe('published');
    expect(screen.getByTestId('location')).toHaveTextContent('tab=cfp');

    fireEvent.click(screen.getByRole('button', { name: 'Đã diễn ra' }));
    await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(3));
    expect(new URL(String(fetchMock.mock.calls[2]?.[0]), 'http://localhost').searchParams.get('status')).toBe('completed');
  });

  it('uses list by default and keeps FullCalendar as the secondary CFP-aware view', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(response([]));
    render(<MemoryRouter initialEntries={['/events?tab=cfp']}><Routes><Route path="/events" element={<><EventsDiscoveryPage /><LocationProbe /></>} /></Routes></MemoryRouter>);
    await screen.findByText('Không có sự kiện phù hợp.');
    expect(screen.queryByTestId('events-calendar')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Lịch' }));
    const calendar = await screen.findByTestId('events-calendar');
    expect(calendar).toHaveAttribute('data-cfp-only', 'true');
    expect(calendar).toHaveAttribute('data-period', 'upcoming');
    expect(screen.getByTestId('location')).toHaveTextContent('view=calendar');
  });

  it('renders retryable API errors with the specified copy', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response('{}', { status: 400 }));
    render(<MemoryRouter initialEntries={['/events']}><Routes><Route path="/events" element={<EventsDiscoveryPage />} /></Routes></MemoryRouter>);
    expect(await screen.findByRole('alert')).toHaveTextContent('Không tải được. Thử lại.');
    expect(screen.getByRole('button', { name: 'Tải lại' })).toBeInTheDocument();
  });
});

import { afterEach, describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import type { EventSummaryView, ListResponse } from '../../types/api';
import { HomePage } from './HomePage';

// Guest visitor: the member-only upcoming-ticket banner must stay empty.
vi.mock('../../context/AuthContext', () => ({ useAuth: () => ({ user: null }) }));

function event(): EventSummaryView {
  return {
    id: 'event-1', title: 'Cloud Day Đà Nẵng', status: 'published',
    starts_at: '2026-12-20T02:00:00Z', ends_at: '2026-12-20T04:00:00Z', timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'in_person', venue_name: 'Hội trường A', venue_address: 'Đà Nẵng', online_url: null },
    capacity: 100, registered_count: 60, seats_remaining: 40, registration_closes_at: null,
    cancellation_deadline: null, registration_window: { closes_at: null, is_open: true },
    speaker_application_window: { enabled: true, closes_at: '2026-12-01T00:00:00Z', is_open: true },
    speaker_materials_closes_at: null, max_speakers: null, approved_speaker_count: 0,
    published_at: '2026-11-01T00:00:00Z', cancelled_at: null, cancellation_reason: null,
    created_at: '2026-11-01T00:00:00Z', updated_at: '2026-11-01T00:00:00Z',
  };
}

function list(data: EventSummaryView[], totalItems: number): ListResponse<EventSummaryView> {
  return { data, meta: { page: 1, page_size: data.length || 1, total_pages: 1, total_items: totalItems } };
}

afterEach(() => vi.restoreAllMocks());

describe('HomePage', () => {
  it('shows only API-backed KPI totals, three-event feed data, CFP, and the empty ticket slot', async () => {
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = new URL(String(input), 'http://localhost');
      return new Response(JSON.stringify(url.searchParams.get('status') === 'completed' ? list([], 7) : list([event()], 12)), { status: 200 });
    });
    const { container } = render(<MemoryRouter><HomePage /></MemoryRouter>);
    expect(await screen.findByText('Cloud Day Đà Nẵng')).toBeInTheDocument();
    expect(container.querySelectorAll('h1')).toHaveLength(1);
    expect(screen.getByRole('heading', { level: 1, name: 'FCAJ Da Nang' })).toBeInTheDocument();
    expect(screen.getByText('12')).toBeInTheDocument();
    expect(screen.getByText('7')).toBeInTheDocument();
    expect(screen.getByText(/Chia sẻ câu chuyện của bạn/)).toBeInTheDocument();
    expect(container.querySelector('[data-slot="upcoming-ticket-banner"]')).toBeEmptyDOMElement();
    expect(screen.queryByText('Câu hỏi thường gặp')).not.toBeInTheDocument();
    expect(fetchMock).toHaveBeenCalledTimes(2);
    const upcomingUrl = new URL(String(fetchMock.mock.calls[0]?.[0]), 'http://localhost');
    expect(upcomingUrl.searchParams.get('page_size')).toBe('3');
  });

  it('uses the specified empty and error copy', async () => {
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async () => new Response(JSON.stringify(list([], 0)), { status: 200 }));
    const empty = render(<MemoryRouter><HomePage /></MemoryRouter>);
    expect(await screen.findByText('Chưa có sự kiện sắp tới.')).toBeInTheDocument();
    empty.unmount();

    fetchMock.mockResolvedValue(new Response('{}', { status: 400 }));
    render(<MemoryRouter><HomePage /></MemoryRouter>);
    expect(await screen.findByRole('alert')).toHaveTextContent('Chưa tải được sự kiện. Thử lại.');
  });
});

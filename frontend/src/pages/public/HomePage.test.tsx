import { afterEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import type { EventSummaryView, ListResponse } from '../../types/api';
import { HomePage } from './HomePage';

// Guest visitor.
vi.mock('../../context/AuthContext', () => ({ useAuth: () => ({ user: null }) }));

function event(): EventSummaryView {
  return {
    id: 'event-1', title: 'Cloud Day Đà Nẵng', status: 'published',
    starts_at: '2026-12-20T02:00:00Z', ends_at: '2026-12-20T04:00:00Z', timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'in_person', venue_name: 'Hội trường A', venue_address: 'Đà Nẵng', online_url: null },
    capacity: 100, registered_count: 60, seats_remaining: 40, registration_opens_at: null, registration_closes_at: null,
    registration_window: { opens_at: null, closes_at: null, is_open: true },
    speaker_application_window: { enabled: true, closes_at: '2026-12-01T00:00:00Z', is_open: true },
    speaker_materials_closes_at: null, max_speakers: null, approved_speaker_count: 0,
    banner_version: '0', banner: null,
    published_at: '2026-11-01T00:00:00Z', cancelled_at: null, cancellation_reason: null,
    has_recap: false, has_recording: false,
    series: null, topic_tags: [],
    created_at: '2026-11-01T00:00:00Z', updated_at: '2026-11-01T00:00:00Z',
  };
}

function list(data: EventSummaryView[], totalItems: number): ListResponse<EventSummaryView> {
  return { data, meta: { page: 1, page_size: data.length || 1, total_pages: 1, total_items: totalItems } };
}

afterEach(() => vi.restoreAllMocks());

describe('HomePage', () => {
  it('features the next meeting and shows the following three as cards with Browse events', async () => {
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      if (String(input).includes('/api/v1/community-partners')) {
        return new Response(JSON.stringify({ data: [] }), { status: 200 });
      }
      const events = [1, 2, 3, 4].map((n) => ({ ...event(), id: `event-${n}`, title: `Cloud Day ${n}` }));
      return new Response(JSON.stringify(list(events, 12)), { status: 200 });
    });
    const { container } = render(<MemoryRouter><HomePage /></MemoryRouter>);
    expect(await screen.findByRole('heading', { level: 3, name: 'Cloud Day 1' })).toBeInTheDocument();
    expect(container.querySelector('[data-slot="featured-meeting"]')).toHaveTextContent('Cloud Day 1');
    expect(screen.getByRole('link', { name: 'Register now' })).toHaveAttribute('href', '/events/event-1');
    expect(container.querySelectorAll('h1')).toHaveLength(1);
    expect(screen.getByRole('heading', { level: 2, name: 'Events' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Past' })).not.toBeInTheDocument();
    const cards = container.querySelectorAll('[data-slot="event-grid-card"]');
    expect(cards).toHaveLength(3);
    expect(cards[0]).toHaveTextContent('Cloud Day 2');
    expect(screen.getByRole('link', { name: 'Browse events' })).toHaveAttribute('href', '/events');
    expect(screen.getByText('Call for talks open')).toBeInTheDocument();
    expect(container.querySelector('[data-slot="become-speaker"] [data-active="true"]')).toHaveTextContent('Stage time');
    expect(container.querySelector('[data-slot="upcoming-ticket-banner"]')).toBeNull();
    const eventCalls = fetchMock.mock.calls.filter(([url]) => !String(url).includes('/api/v1/community-partners'));
    expect(eventCalls).toHaveLength(1);
    const upcomingUrl = new URL(String(eventCalls[0]?.[0]), 'http://localhost');
    expect(upcomingUrl.searchParams.get('page_size')).toBe('4');
  });

  it('UX-06: the featured card uses the event cover and falls back to the default artwork', async () => {
    const withBanner = { ...event(), banner: { id: 'b1', url: '/api/v1/events/event-1/banner/b1', content_type: 'image/webp', width: 1280, height: 720, size_bytes: 1000, updated_at: '2026-11-01T00:00:00Z' } };
    vi.spyOn(globalThis, 'fetch').mockImplementation(async () => new Response(JSON.stringify(list([withBanner], 1)), { status: 200 }));
    const view = render(<MemoryRouter><HomePage /></MemoryRouter>);
    await screen.findByRole('heading', { level: 3, name: 'Cloud Day Đà Nẵng' });
    const img = view.container.querySelector('[data-slot="featured-meeting-media"] img') as HTMLImageElement;
    expect(img.getAttribute('src')).toBe('/api/v1/events/event-1/banner/b1');
    fireEvent.error(img);
    expect(view.container.querySelector('[data-slot="featured-meeting-media"] img')?.getAttribute('src')).toBe('/media/featured-event.png');
    view.unmount();

    vi.spyOn(globalThis, 'fetch').mockImplementation(async () => new Response(JSON.stringify(list([event()], 1)), { status: 200 }));
    const plain = render(<MemoryRouter><HomePage /></MemoryRouter>);
    await screen.findByRole('heading', { level: 3, name: 'Cloud Day Đà Nẵng' });
    expect(plain.container.querySelector('[data-slot="featured-meeting-media"] img')?.getAttribute('src')).toBe('/media/featured-event.png');
  });

  it('uses the specified empty and error copy', async () => {
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async () => new Response(JSON.stringify(list([], 0)), { status: 200 }));
    const empty = render(<MemoryRouter><HomePage /></MemoryRouter>);
    expect(await screen.findByText('No upcoming meetings yet.')).toBeInTheDocument();
    empty.unmount();

    fetchMock.mockResolvedValue(new Response('{}', { status: 400 }));
    render(<MemoryRouter><HomePage /></MemoryRouter>);
    expect(await screen.findByRole('alert')).toHaveTextContent('Could not load meetings. Please try again.');
  });
});

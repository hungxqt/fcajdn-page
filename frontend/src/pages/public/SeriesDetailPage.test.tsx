import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, expect, it, vi } from 'vitest';
import { useAuth } from '../../context/AuthContext';
import type { EventSeriesDetailView } from '../../types/api';
import { SeriesDetailPage } from './SeriesDetailPage';

vi.mock('../../context/AuthContext', () => ({ useAuth: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

it.each([false, true])('takes visitors straight from an empty series to Events (member=%s)', async (member) => {
  const user = member ? ({ id: 'member' } as NonNullable<ReturnType<typeof useAuth>['user']>) : null;
  vi.mocked(useAuth).mockReturnValue({ user } as ReturnType<typeof useAuth>);
  const series: EventSeriesDetailView = {
    id: 'series-1', slug: 'cloud-da-nang', title: 'Cloud Da Nang',
    description: null, region: null, is_archived: false, public_event_count: 0, upcoming_event_count: 0,
    created_at: '2026-12-01T00:00:00Z', updated_at: '2026-12-01T00:00:00Z', events: [],
  };
  vi.spyOn(globalThis, 'fetch').mockResolvedValue(Response.json(series));
  render(
    <MemoryRouter initialEntries={['/series/cloud-da-nang']}>
      <Routes>
        <Route path="/series/:seriesId" element={<SeriesDetailPage />} />
        <Route path="/events" element={<h1>Events destination</h1>} />
      </Routes>
    </MemoryRouter>,
  );

  expect(await screen.findByText('No published events in this series yet')).toBeInTheDocument();
  expect(Boolean(screen.queryByRole('button', { name: 'Follow series' }))).toBe(member);
  const browse = screen.getByRole('link', { name: 'Browse events' });
  expect(browse).toHaveAttribute('href', '/events');
  fireEvent.click(browse);
  expect(screen.getByRole('heading', { name: 'Events destination' })).toBeInTheDocument();
});

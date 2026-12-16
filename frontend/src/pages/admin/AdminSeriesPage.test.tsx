import { cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { MemoryRouter } from 'react-router-dom';
import { AdminSeriesPage } from './AdminSeriesPage';
import type { EventSeriesView } from '../../types/api';

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

it('puts the series list first by default and bounds fifty results across pages', async () => {
  const series: EventSeriesView[] = Array.from({ length: 50 }, (_, index) => ({
    id: String(index + 1),
    slug: 'track-' + (index + 1),
    title: 'Track ' + (index + 1),
    description: null,
    region: null,
    is_archived: false,
    public_event_count: 0,
    upcoming_event_count: 0,
    created_at: '2026-11-18T00:00:00Z',
    updated_at: '2026-11-18T00:00:00Z',
  }));
  vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response(JSON.stringify({ data: series })));
  render(<MemoryRouter><AdminSeriesPage /></MemoryRouter>);

  const first = await screen.findByRole('link', { name: 'Track 1' });
  expect(screen.queryByRole('link', { name: 'Track 11' })).toBeNull();
  const pagers = screen.getAllByRole('navigation', { name: 'Pagination' });
  expect(pagers).toHaveLength(2);
  const [top, bottom] = pagers;
  expect(top.compareDocumentPosition(first) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(first.compareDocumentPosition(bottom) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(top).toHaveTextContent('Page 1 of 5');
  expect(bottom).toHaveTextContent('Page 1 of 5');
  const topTarget = top.parentElement!;
  const scroll = vi.fn();
  topTarget.scrollIntoView = scroll;
  fireEvent.click(within(bottom).getByRole('button', { name: 'Next' }));
  expect(topTarget).toHaveFocus();
  expect(scroll).toHaveBeenCalledWith({ block: 'start' });
  expect(top).toHaveTextContent('Page 2 of 5');
  expect(bottom).toHaveTextContent('Page 2 of 5');
  expect(screen.getByRole('link', { name: 'Track 11' })).toBeInTheDocument();
  expect(screen.queryByRole('link', { name: 'Track 1' })).toBeNull();
  const previous = within(top).getByRole('button', { name: 'Previous' });
  previous.focus();
  fireEvent.click(previous);
  expect(previous).toBeDisabled();
  expect(scroll).toHaveBeenCalledTimes(1);
  expect(bottom).toHaveTextContent('Page 1 of 5');

  const create = screen.getByRole('button', { name: 'Create event series' });
  expect(create).toHaveClass('bg-action-primary');
  expect(create).toHaveAttribute('aria-expanded', 'false');
  expect(screen.queryByRole('textbox', { name: 'Series title' })).toBeNull();
  fireEvent.click(create);
  expect(create).toHaveAttribute('aria-expanded', 'true');
  expect(screen.getByRole('textbox', { name: 'Series title' })).toHaveFocus();
});

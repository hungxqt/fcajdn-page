import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import type { ContributionHistoryItemView, ContributionHistoryView } from '../../types/api';

import { ContributionHistory } from './ContributionHistory';

const { getHistory } = vi.hoisted(() => ({ getHistory: vi.fn() }));
vi.mock('../../lib/contributionsApi', () => ({
  getMemberContributionHistory: (...args: unknown[]) => getHistory(...args),
}));

function item(overrides: Partial<ContributionHistoryItemView>): ContributionHistoryItemView {
  return {
    id: crypto.randomUUID(),
    contributed_on: '2026-12-14',
    kind: 'event_attendance',
    label: 'Event attendance',
    points: 10,
    status: 'counted',
    reversed_on: null,
    replaces_earlier_entry: false,
    description: null,
    event: { id: 'ev-1', title: 'Community Day', linkable: true },
    topic: null,
    ...overrides,
  };
}

function history(items: ContributionHistoryItemView[]): ContributionHistoryView {
  return { items, meta: { page: 1, page_size: 20, total_pages: 1, total_items: items.length } };
}

describe('ContributionHistory', () => {
  beforeEach(() => getHistory.mockReset());
  afterEach(() => cleanup());

  it('labels every status in text and strikes reversed rows through with <del>', async () => {
    getHistory.mockResolvedValue(
      history([
        item({ label: 'Main speaker talk', points: 50 }),
        item({ label: 'Event attendance', status: 'reversed', reversed_on: '2026-12-15' }),
        item({ label: 'Volunteer task', points: 25, status: 'replaced', reversed_on: '2026-12-16' }),
        item({
          label: 'Special contribution',
          points: 20,
          replaces_earlier_entry: true,
          event: { id: null, title: 'Deleted meetup', linkable: false },
        }),
        item({ label: 'Topic proposal', points: 5, event: null, topic: { id: 'tp-1', title: 'Rust on Lambda' } }),
      ]),
    );

    render(
      <MemoryRouter initialEntries={['/members/m-1/contributions?history_page=1']}>
        <ContributionHistory memberId="m-1" />
      </MemoryRouter>,
    );

    const rows = await screen.findAllByRole('listitem');
    expect(rows).toHaveLength(5);
    expect(within(rows[0]).getByText('Counted')).toBeInTheDocument();
    expect(within(rows[0]).getByText('+50')).toBeInTheDocument();
    expect(rows[0].querySelector('del')).toBeNull();

    expect(within(rows[1]).getByText('Reversed on 2026-12-15')).toBeInTheDocument();
    expect(rows[1].querySelector('del')).toHaveTextContent('Event attendance');

    expect(within(rows[2]).getByText('Replaced on 2026-12-16')).toBeInTheDocument();
    expect(rows[2].querySelector('del')).not.toBeNull();

    expect(within(rows[3]).getByText('Replaces an earlier entry')).toBeInTheDocument();
    expect(within(rows[3]).queryByRole('link')).toBeNull();
    expect(within(rows[3]).getByText('Deleted meetup')).toBeInTheDocument();

    expect(within(rows[0]).getByRole('link', { name: 'Community Day' })).toHaveAttribute('href', '/events/ev-1');
    expect(within(rows[4]).getByRole('link', { name: 'Rust on Lambda' })).toHaveAttribute(
      'href',
      '/topic-bank/tp-1',
    );
    expect(getHistory).toHaveBeenCalledWith('m-1', { page: 1 }, expect.anything());
  });

  it('reads the page from ?history_page=', async () => {
    getHistory.mockResolvedValue(history([item({})]));
    render(
      <MemoryRouter initialEntries={['/members/m-1/contributions?history_page=3']}>
        <ContributionHistory memberId="m-1" />
      </MemoryRouter>,
    );
    await screen.findAllByRole('listitem');
    expect(getHistory).toHaveBeenCalledWith('m-1', { page: 3 }, expect.anything());
  });
});

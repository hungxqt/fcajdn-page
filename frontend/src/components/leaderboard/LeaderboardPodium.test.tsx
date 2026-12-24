import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { boardView, entry } from './leaderboard.fixtures';
import { LeaderboardPodium } from './LeaderboardPodium';
import { RankingList } from './RankingList';

function renderPodium(count: number) {
  // Deliberately shuffled: the podium sorts by rank.
  const entries = [entry(2), entry(3), entry(1)].filter((e) => e.rank <= count);
  return render(
    <MemoryRouter>
      <LeaderboardPodium entries={entries} entrance={false} />
    </MemoryRouter>,
  );
}

describe('LeaderboardPodium', () => {
  afterEach(() => cleanup());

  it('renders nothing for an empty podium (no placeholder people)', () => {
    const { container } = renderPodium(0);
    expect(container).toBeEmptyDOMElement();
  });

  it.each([1, 2, 3])('renders %i place(s) in DOM rank order, one link each', (count) => {
    const { container } = renderPodium(count);
    const podium = container.querySelector('[data-slot="leaderboard-podium"]') as HTMLElement;
    expect(podium).toHaveClass(`lb-podium--count-${count}`);
    const items = within(podium).getAllByRole('listitem');
    expect(items.map((li) => li.getAttribute('data-rank'))).toEqual(
      Array.from({ length: count }, (_, i) => String(i + 1)),
    );
    const links = within(podium).getAllByRole('link');
    expect(links).toHaveLength(count);
    links.forEach((link, index) => {
      expect(link).toHaveAttribute('href', `/members/${entry(index + 1).member.id}/contributions`);
      expect(link).toHaveTextContent(`Rank ${index + 1}`);
      expect(link).toHaveTextContent(`Member ${index + 1}`);
      expect(within(link).getByRole('article')).toBeInTheDocument();
      expect(within(link).queryAllByRole('button')).toHaveLength(0);
    });
    // Two reserved name lines with the full name in the title.
    expect(within(podium).getByRole('heading', { name: 'Member 1' })).toHaveAttribute('title', 'Member 1');
  });

  it('marks the entrance only when asked', () => {
    const { container, rerender } = render(
      <MemoryRouter>
        <LeaderboardPodium entries={[entry(1), entry(2)]} entrance />
      </MemoryRouter>,
    );
    expect(container.querySelectorAll('[data-entrance]')).toHaveLength(2);
    rerender(
      <MemoryRouter>
        <LeaderboardPodium entries={[entry(1), entry(2)]} entrance={false} />
      </MemoryRouter>,
    );
    expect(container.querySelectorAll('[data-entrance]')).toHaveLength(0);
  });
});

describe('RankingList', () => {
  afterEach(() => cleanup());

  it('starts the ordered list at the first rank and shows the range line', () => {
    const board = boardView({ ranked_members: 34 });
    render(
      <MemoryRouter>
        <RankingList
          items={board.items}
          meta={board.meta}
          listRange={board.list_range}
          rankedMembers={board.ranked_members}
          loading={false}
          onPageChange={() => undefined}
        />
      </MemoryRouter>,
    );
    expect(screen.getByText('Showing ranks 4–28 of 34 ranked members')).toBeInTheDocument();
    const list = screen.getAllByRole('list').find((el) => el.tagName === 'OL') as HTMLOListElement;
    expect(list).toHaveAttribute('start', '4');
    const rows = within(list).getAllByRole('link');
    expect(rows).toHaveLength(25);
    expect(rows[0]).toHaveTextContent('Rank 4');
    expect(rows[24]).toHaveTextContent('Rank 28');
  });

  it('reads page 2 from list_range and marks the viewer row', () => {
    const items = Array.from({ length: 6 }, (_, i) => entry(29 + i, { is_viewer: i === 2 }));
    render(
      <MemoryRouter>
        <RankingList
          items={items}
          meta={{ page: 2, page_size: 25, total_pages: 2, total_items: 31 }}
          listRange={{ first: 29, last: 34 }}
          rankedMembers={34}
          loading={false}
          onPageChange={() => undefined}
        />
      </MemoryRouter>,
    );
    expect(screen.getByText('Showing ranks 29–34 of 34 ranked members')).toBeInTheDocument();
    const list = screen.getAllByRole('list').find((el) => el.tagName === 'OL') as HTMLOListElement;
    expect(list).toHaveAttribute('start', '29');
    const viewerRow = within(list).getByText('You').closest('li');
    expect(viewerRow).toHaveAttribute('data-viewer');
    expect(viewerRow).toHaveTextContent('Rank 31');
  });

  it('shows row skeletons while a page loads', () => {
    const board = boardView();
    const { container } = render(
      <MemoryRouter>
        <RankingList
          items={board.items}
          meta={board.meta}
          listRange={board.list_range}
          rankedMembers={board.ranked_members}
          loading
          onPageChange={() => undefined}
        />
      </MemoryRouter>,
    );
    expect(container.querySelector('[data-slot="ranking-skeleton"]')).toBeInTheDocument();
    expect(screen.queryAllByRole('link')).toHaveLength(0);
  });
});

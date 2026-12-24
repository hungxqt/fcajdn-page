import { useId } from 'react';
import type { LeaderboardEntryView, LeaderboardRangeView, PageMeta } from '../../types/api';
import { PaginatedList } from '../ui/PaginatedList';
import { rankRangeText } from './leaderboardFormat';
import { RankingRow } from './RankingRow';

const SKELETON_ROWS = 8;

export interface RankingListProps {
  items: LeaderboardEntryView[];
  meta: PageMeta;
  listRange: LeaderboardRangeView | null;
  rankedMembers: number;
  /** Replaces only the rows with skeletons while a new page loads. */
  loading: boolean;
  onPageChange: (page: number) => void;
}

/** Ranks 4 and up in an `<ol start>`, with the range line above it on every page. */
export function RankingList({ items, meta, listRange, rankedMembers, loading, onPageChange }: RankingListProps) {
  const headingId = useId();
  const rangeText = rankRangeText(listRange, rankedMembers);

  return (
    <section aria-labelledby={headingId} className="flex flex-col gap-3" aria-busy={loading || undefined}>
      <h2 id={headingId} className="section-title m-0">
        Ranking
      </h2>
      <PaginatedList meta={meta} onPageChange={onPageChange}>
        {rangeText ? (
          <p className="m-0 mb-2 text-sm text-text-muted" data-slot="rank-range">
            {rangeText}
          </p>
        ) : null}
        {loading ? (
          <ol className="lb-rows" aria-hidden="true" data-slot="ranking-skeleton">
            {Array.from({ length: Math.max(1, Math.min(SKELETON_ROWS, items.length || SKELETON_ROWS)) }, (_, i) => (
              <li key={i} className="lb-row-item">
                <div className="lb-row lb-skeleton" />
              </li>
            ))}
          </ol>
        ) : items.length > 0 ? (
          <ol className="lb-rows" start={listRange?.first ?? items[0]?.rank ?? 4}>
            {items.map((entry) => (
              <RankingRow key={entry.member.id} entry={entry} />
            ))}
          </ol>
        ) : (
          <p className="m-0 text-sm text-text-muted">This page has no ranked members.</p>
        )}
      </PaginatedList>
    </section>
  );
}

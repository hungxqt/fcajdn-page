import { memo, useId } from 'react';
import type { LeaderboardEntryView } from '../../types/api';
import { PodiumCard } from './PodiumCard';

export interface LeaderboardPodiumProps {
  entries: LeaderboardEntryView[];
  /** True only for the first podium of a page mount. */
  entrance: boolean;
}

/**
 * Up to three places, never padded. DOM order is rank order; grid areas place them 2-1-3 from
 * 768 px. Memoized so page changes, which keep the same podium array, don't re-render it.
 */
export const LeaderboardPodium = memo(function LeaderboardPodium({
  entries,
  entrance,
}: LeaderboardPodiumProps) {
  const headingId = useId();
  if (entries.length === 0) return null;
  const places = [...entries].sort((a, b) => a.rank - b.rank).slice(0, 3);

  return (
    <section aria-labelledby={headingId}>
      <h2 id={headingId} className="sr-only">
        Top contributors
      </h2>
      <ol className={`lb-podium lb-podium--count-${places.length}`} data-slot="leaderboard-podium">
        {places.map((entry) => (
          <PodiumCard key={entry.member.id} entry={entry} entrance={entrance} />
        ))}
      </ol>
    </section>
  );
});

/** Skeleton sized like the real podium, so the layout doesn't shift when data arrives. */
export function LeaderboardPodiumSkeleton() {
  return (
    <ol className="lb-podium lb-podium--count-3" aria-hidden="true" data-slot="leaderboard-podium-skeleton">
      {[1, 2, 3].map((rank) => (
        <li key={rank} className="lb-podium-item" data-rank={rank}>
          <div className="lb-podium-card lb-skeleton" />
        </li>
      ))}
    </ol>
  );
}

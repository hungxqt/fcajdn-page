import type { ContributionSummaryView } from '../../types/api';
import { formatPoints } from '../leaderboard/leaderboardFormat';

/** Three metrics in one row, without separate cards. */
export function ContributionOverview({ summary }: { summary: ContributionSummaryView }) {
  const ranked = summary.all_time_rank !== null && summary.ranked_members !== null;
  return (
    <dl className="contrib-overview m-0" data-slot="contribution-overview">
      <div className="contrib-overview-item">
        <dt className="text-xs text-text-muted">Total points</dt>
        <dd className="m-0 font-mono text-2xl font-semibold text-text-strong tabular-nums">
          {formatPoints(summary.total_points)}
        </dd>
      </div>
      <div className="contrib-overview-item">
        <dt className="text-xs text-text-muted">All-time rank</dt>
        <dd className="m-0 font-mono text-2xl font-semibold text-text-strong tabular-nums">
          {ranked ? (
            <>
              {summary.all_time_rank}
              <span className="text-sm font-normal text-text-muted"> of {summary.ranked_members}</span>
            </>
          ) : (
            <span className="font-sans text-sm font-normal text-text-muted">Not ranked</span>
          )}
        </dd>
      </div>
      <div className="contrib-overview-item">
        <dt className="text-xs text-text-muted">Events contributed</dt>
        <dd className="m-0 font-mono text-2xl font-semibold text-text-strong tabular-nums">
          {summary.events_contributed.toLocaleString('en-US')}
        </dd>
      </div>
    </dl>
  );
}

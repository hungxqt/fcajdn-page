import { useId } from 'react';
import { Link } from 'react-router-dom';
import type { LeaderboardViewerView } from '../../types/api';
import {
  eventsContributedLabel,
  formatPoints,
  ineligibleReasonText,
  LEADERBOARD_SETTING_HREF,
} from './leaderboardFormat';

function safeContributionsUrl(url: string): string | null {
  return /^\/members\/[^/?#]+\/contributions$/.test(url) ? url : null;
}

/** The signed-in member's standing for the selected period. Never sticky. */
export function MyRankingPanel({ viewer, periodLabel }: { viewer: LeaderboardViewerView; periodLabel: string }) {
  const headingId = useId();
  const ownPage = safeContributionsUrl(viewer.contributions_url);
  const ranked = viewer.eligible && viewer.rank !== null;

  return (
    <section aria-labelledby={headingId} className="lb-my-ranking" data-slot="my-ranking">
      <h2 id={headingId} className="m-0 text-sm font-semibold text-text-strong">
        My ranking <span className="font-normal text-text-muted">· {periodLabel}</span>
      </h2>
      <dl className="lb-my-ranking-stats m-0">
        <div>
          <dt className="text-xs text-text-muted">Rank</dt>
          <dd className="m-0 font-mono text-lg font-semibold text-text-strong tabular-nums">
            {ranked ? `#${viewer.rank}` : 'Not ranked'}
          </dd>
        </div>
        <div>
          <dt className="text-xs text-text-muted">Points</dt>
          <dd className="m-0 font-mono text-lg font-semibold text-text-strong tabular-nums">
            {formatPoints(viewer.total_points)}
          </dd>
        </div>
        <div>
          <dt className="text-xs text-text-muted">Events</dt>
          <dd className="m-0 text-sm text-text-default">{eventsContributedLabel(viewer.events_contributed)}</dd>
        </div>
      </dl>
      {!ranked ? (
        <p className="m-0 text-sm text-text-muted">
          {ineligibleReasonText(viewer.reason)}{' '}
          {viewer.reason === 'profile_private' || viewer.reason === 'not_opted_in' ? (
            <Link to={LEADERBOARD_SETTING_HREF} className="text-text-strong underline underline-offset-4">
              Change this in your profile settings
            </Link>
          ) : null}
        </p>
      ) : null}
      {ownPage ? (
        <Link to={ownPage} className="text-sm text-text-strong underline underline-offset-4">
          View my contributions
        </Link>
      ) : null}
    </section>
  );
}

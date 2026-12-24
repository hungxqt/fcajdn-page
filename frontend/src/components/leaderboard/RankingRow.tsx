import { Link, useNavigate } from 'react-router-dom';
import type { LeaderboardEntryView } from '../../types/api';
import { MemberAvatar } from '../members/MemberAvatar';
import { Badge } from '../ui/Card';
import { handleContributionLinkClick, preloadContributionPage } from './contributionNavigation';
import { contributionsHref, eventsContributedLabel, formatPoints } from './leaderboardFormat';

const warmUp = () => {
  void preloadContributionPage().catch(() => undefined);
};

/** One ranked member from rank 4: a single link per row. */
export function RankingRow({ entry }: { entry: LeaderboardEntryView }) {
  const navigate = useNavigate();
  const href = contributionsHref(entry.member.id);

  return (
    <li className="lb-row-item" data-viewer={entry.is_viewer ? '' : undefined}>
      <Link
        to={href}
        className="lb-row"
        data-slot="ranking-row"
        onClick={(event) => handleContributionLinkClick(event, navigate, href, entry.member.name)}
        onPointerEnter={warmUp}
        onFocus={warmUp}
        onTouchStart={warmUp}
      >
        <span className="lb-row-rank font-mono text-sm font-semibold text-text-strong tabular-nums">
          <span className="sr-only">Rank </span>
          {entry.rank}
        </span>
        <span className="lb-row-member">
          <MemberAvatar name={entry.member.name} avatarUrl={entry.member.avatar_url} size="sm" />
          <span className="lb-row-name-block">
            <span className="lb-row-name text-sm font-medium text-text-strong" title={entry.member.name}>
              {entry.member.name}
            </span>
            {entry.is_viewer ? <Badge tone="outline">You</Badge> : null}
          </span>
        </span>
        <span className="lb-row-events text-xs text-text-muted">
          {eventsContributedLabel(entry.events_contributed)}
        </span>
        <span className="lb-row-points text-sm text-text-strong">
          <span className="font-mono font-semibold tabular-nums">{formatPoints(entry.total_points)}</span>{' '}
          <span className="text-xs text-text-muted">points</span>
        </span>
      </Link>
    </li>
  );
}

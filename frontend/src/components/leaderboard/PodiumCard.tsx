import { Medal, Trophy } from 'lucide-react';
import { Link, useNavigate } from 'react-router-dom';
import type { LeaderboardEntryView } from '../../types/api';
import { MemberAvatar } from '../members/MemberAvatar';
import { AnimatedPoints } from './AnimatedPoints';
import { handleContributionLinkClick, preloadContributionPage } from './contributionNavigation';
import { contributionsHref, eventsContributedLabel } from './leaderboardFormat';

const warmUp = () => {
  void preloadContributionPage().catch(() => undefined);
};

export interface PodiumCardProps {
  entry: LeaderboardEntryView;
  /** First podium render of this page mount: entrance and counter motions. */
  entrance: boolean;
}

/** One podium place: a single link wrapping an article (single-destination card). */
export function PodiumCard({ entry, entrance }: PodiumCardProps) {
  const navigate = useNavigate();
  const href = contributionsHref(entry.member.id);
  const Mark = entry.rank === 1 ? Trophy : Medal;

  return (
    <li className="lb-podium-item" data-rank={entry.rank} data-entrance={entrance ? '' : undefined}>
      <Link
        to={href}
        className="lb-podium-card"
        data-slot="podium-card"
        onClick={(event) => handleContributionLinkClick(event, navigate, href, entry.member.name)}
        onPointerEnter={warmUp}
        onFocus={warmUp}
        onTouchStart={warmUp}
      >
        <article className="lb-podium-article">
          <p className="lb-podium-rank m-0">
            <span
              aria-hidden="true"
              className={`lb-honor-text lb-honor-text--${entry.rank} font-mono font-semibold tabular-nums ${
                entry.rank === 1 ? 'text-2xl' : 'text-lg'
              }`}
            >
              {entry.rank}
            </span>
            <Mark
              aria-hidden="true"
              className={`lb-honor-text lb-honor-text--${entry.rank} size-5`}
              strokeWidth={1.75}
            />
            <span className="sr-only">Rank {entry.rank}</span>
          </p>
          <MemberAvatar
            name={entry.member.name}
            avatarUrl={entry.member.avatar_url}
            size={entry.rank === 1 ? 'xl' : 'lg'}
            honorRank={entry.rank}
          />
          <h3 className="lb-name m-0 text-base font-semibold text-text-strong" title={entry.member.name}>
            {entry.member.name}
          </h3>
          <p className="m-0 text-text-strong">
            <AnimatedPoints
              value={entry.total_points}
              animate={entrance}
              className="font-mono text-lg font-semibold"
            />{' '}
            <span className="text-sm text-text-muted">points</span>
          </p>
          <p className="m-0 text-xs text-text-muted">{eventsContributedLabel(entry.events_contributed)}</p>
        </article>
      </Link>
    </li>
  );
}

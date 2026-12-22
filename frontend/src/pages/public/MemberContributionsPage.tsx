import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useLocation, useParams } from 'react-router-dom';
import { ContributionBreakdown } from '../../components/contributions/ContributionBreakdown';
import { ContributionHistory } from '../../components/contributions/ContributionHistory';
import { ContributionOverview } from '../../components/contributions/ContributionOverview';
import { ContributionTrend, type TrendMonths } from '../../components/contributions/ContributionTrend';
import type { ContributionNavigationState } from '../../components/leaderboard/contributionNavigation';
import { formatPoints, LEADERBOARD_SETTING_HREF } from '../../components/leaderboard/leaderboardFormat';
import { readLastLeaderboardUrl } from '../../components/leaderboard/leaderboardUrlState';
import { MemberProfileHeader } from '../../components/members/MemberProfileHeader';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { RemoteUpdateNotice } from '../../components/ui/RemoteUpdateNotice';
import { useRealtimeDirtyNotice } from '../../hooks/useRealtimeDirtyNotice';
import { ApiError } from '../../lib/api';
import { getMemberContributions } from '../../lib/contributionsApi';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { getPublicMemberProfile } from '../../lib/membersApi';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { ContributionSummaryView, MemberProfileView } from '../../types/api';
import { NotFoundPage } from '../NotFoundPage';
import '../../styles/leaderboard.css';

type LoadStatus = 'loading' | 'ready' | 'not_found' | 'error';

const NOOP = () => undefined;

function ownerUnlistedReason(profile: MemberProfileView, summary: ContributionSummaryView): string {
  if (!profile.public_profile_enabled) return 'your public profile is private';
  if (!summary.publicly_listed) return 'you have not chosen to appear on the leaderboard';
  return 'you have no points yet';
}

function BackLink({ href }: { href: string }) {
  return (
    <Link to={href} className="text-sm text-text-subtle underline underline-offset-4 hover:text-text-strong">
      &larr; Back to leaderboard
    </Link>
  );
}

export function MemberContributionsPage() {
  const { memberId = '' } = useParams<{ memberId: string }>();
  const location = useLocation();
  const navState = (location.state ?? null) as ContributionNavigationState | null;
  const focusHeading = navState?.focusHeading === true;
  const [backHref] = useState(() => readLastLeaderboardUrl());

  const [profile, setProfile] = useState<MemberProfileView | null>(null);
  const [summary, setSummary] = useState<ContributionSummaryView | null>(null);
  const [status, setStatus] = useState<LoadStatus>('loading');
  const [error, setError] = useState<string | null>(null);
  const [months, setMonths] = useState<TrendMonths>(12);
  const [trendLoading, setTrendLoading] = useState(false);
  const [reloadToken, setReloadToken] = useState(0);

  const monthsRef = useRef<TrendMonths>(12);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const containerRef = useRef<HTMLDivElement>(null);
  const focusedKeyRef = useRef<string | null>(null);

  useDocumentTitle(
    profile ? `Contributions: ${profile.name}` : status === 'not_found' ? 'Page not found' : 'Contributions',
    { fallbackTitle: 'Contributions' },
  );

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(async () => {
      if (controller.signal.aborted) return;
      setStatus((previous) => (previous === 'ready' ? previous : 'loading'));
      const [profileResult, summaryResult] = await Promise.allSettled([
        getPublicMemberProfile(memberId, { signal: controller.signal }),
        getMemberContributions(memberId, { months: monthsRef.current }, { signal: controller.signal }),
      ]);
      if (controller.signal.aborted) return;
      const failures = [profileResult, summaryResult]
        .filter((result): result is PromiseRejectedResult => result.status === 'rejected')
        .map((result) => result.reason as unknown);
      if (failures.some((reason) => reason instanceof ApiError && reason.status === 404)) {
        setStatus('not_found');
        return;
      }
      if (profileResult.status === 'rejected' || summaryResult.status === 'rejected') {
        setError(getFriendlyErrorMessage(failures[0]));
        setStatus((previous) => (previous === 'ready' ? previous : 'error'));
        return;
      }
      setProfile(profileResult.value);
      setSummary(summaryResult.value);
      setError(null);
      setStatus('ready');
    });
    return () => controller.abort();
  }, [memberId, reloadToken]);

  // Focus the <h1> once per navigation, after the first load settles, unless focus moved already.
  useEffect(() => {
    if (status === 'loading' || !focusHeading) return;
    if (focusedKeyRef.current === location.key) return;
    focusedKeyRef.current = location.key;
    const active = document.activeElement;
    if (active && active !== document.body) return;
    const heading = headingRef.current ?? containerRef.current?.querySelector<HTMLElement>('h1') ?? null;
    if (!heading) return;
    if (!heading.hasAttribute('tabindex')) heading.setAttribute('tabindex', '-1');
    heading.focus({ preventScroll: true });
  }, [status, focusHeading, location.key]);

  const changeMonths = useCallback(
    (next: TrendMonths) => {
      monthsRef.current = next;
      setMonths(next);
      setTrendLoading(true);
      getMemberContributions(memberId, { months: next })
        .then((res) => {
          if (monthsRef.current === next) setSummary(res);
        })
        .catch((err: unknown) => {
          if (monthsRef.current === next) setError(getFriendlyErrorMessage(err));
        })
        .finally(() => {
          if (monthsRef.current === next) setTrendLoading(false);
        });
    },
    [memberId],
  );

  const pid = summary?.member.id ?? profile?.id ?? memberId;
  const topics = useMemo(() => (pid ? [`member:${pid}:contributions`] : []), [pid]);
  const { hasRemoteUpdate, markSynced } = useRealtimeDirtyNotice({
    module: 'realtime.community',
    topics,
    enabled: status === 'ready',
    isDirty: true,
    onCleanUpdate: NOOP,
  });

  const refresh = useCallback(() => {
    markSynced();
    setReloadToken((token) => token + 1);
  }, [markSynced]);

  if (status === 'not_found') {
    return (
      <div ref={containerRef}>
        <NotFoundPage />
      </div>
    );
  }

  if (status === 'error' || (status === 'ready' && (!profile || !summary))) {
    return (
      <div ref={containerRef} className="mx-auto flex w-full max-w-(--layout-reading-max) flex-col gap-4">
        <BackLink href={backHref} />
        <h1 className="page-title m-0">Contributions</h1>
        <Alert
          tone="destructive"
          action={
            <Button type="button" variant="secondary" size="sm" onClick={() => setReloadToken((t) => t + 1)}>
              Try again
            </Button>
          }
        >
          {error ?? 'Could not load these contributions.'}
        </Alert>
      </div>
    );
  }

  if (status === 'loading' || !profile || !summary) {
    return (
      <div
        ref={containerRef}
        className="mx-auto flex w-full max-w-(--layout-reading-max) flex-col gap-6"
        data-slot="contribution-page-skeleton"
        aria-busy="true"
      >
        <div>
          <BackLink href={backHref} />
        </div>
        <Card>
          <div className="flex flex-wrap items-start gap-5">
            <span className="member-avatar member-avatar--xl lb-skeleton" aria-hidden="true" />
            <div className="min-w-0 flex-1">
              {navState?.memberName ? (
                <p className="page-title m-0 mt-2">{navState.memberName}</p>
              ) : (
                <span className="contrib-skeleton-line lb-skeleton" aria-hidden="true" />
              )}
              <span className="sr-only" role="status">
                Loading contributions…
              </span>
            </div>
          </div>
        </Card>
        <div className="contrib-skeleton-block lb-skeleton" aria-hidden="true" />
      </div>
    );
  }

  const ranked = summary.all_time_rank !== null && summary.ranked_members !== null;
  const honorRank = summary.honor_rank;
  const meta = ranked ? (
    <p className="m-0 text-sm text-text-muted" data-slot="contribution-rank-line">
      All-time rank{' '}
      <span
        className={`font-mono font-semibold tabular-nums ${
          honorRank ? `lb-honor-text lb-honor-text--${honorRank}` : 'text-text-strong'
        }`}
      >
        {summary.all_time_rank}
      </span>{' '}
      of <span className="font-mono tabular-nums">{summary.ranked_members}</span>
    </p>
  ) : summary.is_owner ? (
    <p className="m-0 text-sm text-text-muted" data-slot="contribution-rank-line">
      Not on the public leaderboard: {ownerUnlistedReason(profile, summary)}.{' '}
      <Link to={LEADERBOARD_SETTING_HREF} className="text-text-strong underline underline-offset-4">
        Profile settings
      </Link>
    </p>
  ) : null;

  const aside = (
    <div className="contrib-header-aside">
      <p className="m-0 font-mono text-2xl font-semibold text-text-strong tabular-nums">
        {formatPoints(summary.total_points)}
      </p>
      <p className="m-0 text-xs text-text-muted">total points</p>
      {summary.latest_badge ? (
        <p className="m-0 mt-1 text-sm text-text-default">
          <span className="text-xs text-text-muted">Latest badge: </span>
          {summary.latest_badge.name}
        </p>
      ) : null}
    </div>
  );

  return (
    <div ref={containerRef} className="mx-auto flex w-full max-w-(--layout-reading-max) flex-col gap-6" data-slot="contribution-page">
      <div>
        <BackLink href={backHref} />
      </div>

      <MemberProfileHeader
        profile={profile}
        compact
        avatarSize="xl"
        honorRank={honorRank}
        meta={meta}
        aside={aside}
        headingRef={headingRef}
      />

      <RemoteUpdateNotice
        visible={hasRemoteUpdate}
        message="These contributions have changed."
        actionLabel="Refresh"
        onSyncLatest={refresh}
      />

      {error ? <Alert tone="destructive">{error}</Alert> : null}

      <section className="flex flex-col gap-6" aria-labelledby="contributions-heading">
        <h2 id="contributions-heading" className="section-title m-0">
          Contributions
        </h2>
        <ContributionOverview summary={summary} />
        <ContributionBreakdown breakdown={summary.breakdown} adjustments={summary.adjustments} />
        <ContributionTrend
          trend={summary.trend}
          months={months}
          loading={trendLoading}
          onMonthsChange={changeMonths}
        />
        <ContributionHistory memberId={summary.member.id} reloadToken={reloadToken} />
      </section>
    </div>
  );
}

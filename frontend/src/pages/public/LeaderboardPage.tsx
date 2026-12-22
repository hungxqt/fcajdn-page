import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useLocation, useSearchParams } from 'react-router-dom';
import { HowPointsWork } from '../../components/leaderboard/HowPointsWork';
import {
  LeaderboardPodium,
  LeaderboardPodiumSkeleton,
} from '../../components/leaderboard/LeaderboardPodium';
import { LEADERBOARD_SETTING_HREF } from '../../components/leaderboard/leaderboardFormat';
import {
  currentBusinessMonth,
  formatUpdatedAt,
  leaderboardSearchParams,
  parseLeaderboardSearch,
  periodKey,
  selectableMonths,
  selectableYears,
  writeLastLeaderboardUrl,
} from '../../components/leaderboard/leaderboardUrlState';
import { MyRankingPanel } from '../../components/leaderboard/MyRankingPanel';
import { PeriodSelector, type PeriodSelection } from '../../components/leaderboard/PeriodSelector';
import { RankingList } from '../../components/leaderboard/RankingList';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { EmptyState } from '../../components/ui/Feedback';
import { RemoteUpdateNotice } from '../../components/ui/RemoteUpdateNotice';
import { useOptionalAuth } from '../../context/AuthContext';
import { useCommunityFeatures } from '../../hooks/useCommunityFeatures';
import { useRealtimeDirtyNotice } from '../../hooks/useRealtimeDirtyNotice';
import { ApiError } from '../../lib/api';
import { getLeaderboard } from '../../lib/contributionsApi';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { withNextParam } from '../../lib/redirect';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { LeaderboardEntryView, LeaderboardView } from '../../types/api';
import { NotFoundPage } from '../NotFoundPage';
import '../../styles/leaderboard.css';

const LEADERBOARD_TOPICS = ['community:leaderboard'];
const NOOP = () => undefined;
export const SNAPSHOT_UPDATED_ANNOUNCEMENT = 'The leaderboard was updated to the latest results.';

type LoadStatus = 'loading' | 'ready' | 'error' | 'not_found';

interface PodiumState {
  /** Unique per podium replacement; the entrance runs only for the first one of a mount. */
  key: number;
  entries: LeaderboardEntryView[];
}

export function LeaderboardPage() {
  useDocumentTitle('Community Leaderboard');
  const auth = useOptionalAuth();
  const signedIn = Boolean(auth?.user);
  const location = useLocation();
  const [searchParams, setSearchParams] = useSearchParams();
  const [current] = useState(() => currentBusinessMonth());
  const urlState = useMemo(() => parseLeaderboardSearch(searchParams, current), [searchParams, current]);
  const { period, year, month, page } = urlState;
  const key = periodKey(urlState);
  const { config } = useCommunityFeatures();

  const [board, setBoard] = useState<LeaderboardView | null>(null);
  const [podium, setPodium] = useState<PodiumState | null>(null);
  const [entranceKey, setEntranceKey] = useState<number | null>(null);
  const [status, setStatus] = useState<LoadStatus>('loading');
  const [pageLoading, setPageLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [staleNotice, setStaleNotice] = useState(false);
  const [announcement, setAnnouncement] = useState('');
  const [reloadToken, setReloadToken] = useState(0);

  /** The revision of the first response for the current period; sent as `as_of` on page changes. */
  const keptRef = useRef<{ periodKey: string; revision: number } | null>(null);
  const dropAsOfRef = useRef(false);
  const podiumSeqRef = useRef(0);

  const { hasRemoteUpdate, markSynced } = useRealtimeDirtyNotice({
    module: 'realtime.community',
    topics: LEADERBOARD_TOPICS,
    isDirty: true,
    onCleanUpdate: NOOP,
  });

  useEffect(() => {
    writeLastLeaderboardUrl(`${location.pathname}${location.search}`);
  }, [location.pathname, location.search]);

  useEffect(() => {
    const controller = new AbortController();
    const kept = keptRef.current;
    const keepRevision = kept !== null && kept.periodKey === key && !dropAsOfRef.current;
    const asOf = keepRevision ? kept.revision : null;
    dropAsOfRef.current = false;

    void Promise.resolve().then(async () => {
      if (controller.signal.aborted) return;
      if (keepRevision) {
        setPageLoading(true);
      } else {
        setStatus('loading');
      }
      try {
        const res = await getLeaderboard(
          { period, year, month, page, asOf },
          { signal: controller.signal },
        );
        if (controller.signal.aborted) return;
        if (asOf === null || res.snapshot_expired) {
          keptRef.current = { periodKey: key, revision: res.revision };
          podiumSeqRef.current += 1;
          const podiumKey = podiumSeqRef.current;
          setPodium({ key: podiumKey, entries: res.podium });
          setEntranceKey((first) => first ?? podiumKey);
          setStaleNotice(false);
          markSynced();
          setAnnouncement(res.snapshot_expired ? SNAPSHOT_UPDATED_ANNOUNCEMENT : '');
        } else if (res.latest_revision > asOf) {
          setStaleNotice(true);
        }
        setBoard(res);
        setError(null);
        setStatus('ready');
      } catch (err) {
        if (controller.signal.aborted) return;
        if (err instanceof ApiError && err.status === 404) {
          setStatus('not_found');
        } else {
          setError(getFriendlyErrorMessage(err));
          setStatus('error');
        }
      } finally {
        if (!controller.signal.aborted) setPageLoading(false);
      }
    });

    return () => controller.abort();
  }, [key, period, year, month, page, reloadToken, markSynced]);

  const refresh = useCallback(() => {
    dropAsOfRef.current = true;
    setReloadToken((token) => token + 1);
  }, []);

  const retry = useCallback(() => {
    setReloadToken((token) => token + 1);
  }, []);

  const changePeriod = useCallback(
    (next: PeriodSelection) => {
      setSearchParams(leaderboardSearchParams({ ...next, page: 1 }), { replace: true });
    },
    [setSearchParams],
  );

  const changePage = useCallback(
    (nextPage: number) => {
      setSearchParams(leaderboardSearchParams({ ...urlState, page: nextPage }));
    },
    [setSearchParams, urlState],
  );

  if (status === 'not_found') {
    return <NotFoundPage />;
  }

  const years = selectableYears(config?.earliest_period, current, year);
  const months = selectableMonths(year ?? current.year, current);
  const updated = board?.updated_at ? formatUpdatedAt(board.updated_at) : null;
  const showNotice = hasRemoteUpdate || staleNotice;
  const loading = status === 'loading';
  const empty = status === 'ready' && board !== null && board.ranked_members === 0;
  const loginHref = withNextParam('/login', `${location.pathname}${location.search}`);

  return (
    <div className="mx-auto flex w-full max-w-(--layout-container-max) flex-col gap-6" data-slot="leaderboard-page">
      <header className="flex flex-col gap-4">
        <div className="max-w-2xl">
          <h1 className="page-title m-0">
            Community Leaderboard
          </h1>
          <p className="ui-m-0 mt-2 text-sm text-text-muted sm:text-base">
            Points recognise verified contributions to the FCAJ Da Nang community, from attending
            events to speaking and volunteering.
          </p>
          {updated && board?.updated_at ? (
            <p className="ui-m-0 mt-2 text-xs text-text-muted">
              Updated{' '}
              <time dateTime={board.updated_at} className="font-mono">
                {updated.text}
                {updated.zoneLabel ? ` ${updated.zoneLabel}` : ''}
              </time>
            </p>
          ) : null}
        </div>
        <PeriodSelector
          value={{ period, year, month }}
          years={years}
          months={months}
          current={current}
          onChange={changePeriod}
        />
        <HowPointsWork rules={config?.rules ?? []} />
      </header>

      <p className="sr-only" role="status" aria-live="polite" data-slot="leaderboard-announcement">
        {announcement}
      </p>

      <RemoteUpdateNotice
        visible={showNotice}
        message="The leaderboard has new results."
        actionLabel="Refresh"
        onSyncLatest={refresh}
      />

      {status === 'error' ? (
        <Alert
          tone="destructive"
          action={
            <Button type="button" variant="secondary" size="sm" onClick={retry}>
              Try again
            </Button>
          }
        >
          {error ?? 'Could not load the leaderboard.'}
        </Alert>
      ) : null}

      {loading ? (
        <div className="flex flex-col gap-6" role="status" aria-live="polite">
          <span className="sr-only">Loading the leaderboard…</span>
          <LeaderboardPodiumSkeleton />
          <ol className="lb-rows" aria-hidden="true">
            {Array.from({ length: 6 }, (_, i) => (
              <li key={i} className="lb-row-item">
                <div className="lb-row lb-skeleton" />
              </li>
            ))}
          </ol>
        </div>
      ) : null}

      {empty ? (
        <EmptyState
          title={
            board?.period.kind === 'all'
              ? 'No one is on the leaderboard yet'
              : `No ranked members for ${board?.period.label ?? 'this period'}`
          }
          description={
            signedIn
              ? 'Members appear here once they choose to show themselves on the leaderboard in their profile settings and have points in this period.'
              : 'Members appear here once they choose to show themselves on the leaderboard and have points in this period.'
          }
          action={
            <Button asChild variant="secondary" size="sm">
              {signedIn ? (
                <Link to={LEADERBOARD_SETTING_HREF}>Show me on the leaderboard</Link>
              ) : (
                <Link to={loginHref}>Sign in</Link>
              )}
            </Button>
          }
        />
      ) : null}

      {!loading && board && !empty ? (
        <>
          {podium ? (
            <LeaderboardPodium entries={podium.entries} entrance={podium.key === entranceKey} />
          ) : null}
          {board.viewer ? <MyRankingPanel viewer={board.viewer} periodLabel={board.period.label} /> : null}
          {board.meta.total_items > 0 ? (
            <RankingList
              items={board.items}
              meta={board.meta}
              listRange={board.list_range}
              rankedMembers={board.ranked_members}
              loading={pageLoading}
              onPageChange={changePage}
            />
          ) : null}
        </>
      ) : null}
      {!loading && empty && board?.viewer ? (
        <MyRankingPanel viewer={board.viewer} periodLabel={board.period.label} />
      ) : null}
    </div>
  );
}

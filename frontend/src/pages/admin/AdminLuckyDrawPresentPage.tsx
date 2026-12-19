import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import {
  ArrowLeft,
  CheckCircle2,
  Maximize2,
  Minimize2,
  RefreshCw,
  RotateCcw,
  Sparkles,
} from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Badge } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { LoadingState } from '../../components/ui/Feedback';
import { NativeSelect } from '../../components/ui/NativeSelect';
import { StatusPill } from '../../components/ui/StatusPill';
import { useAuth } from '../../context/AuthContext';
import { useEventStream } from '../../hooks/useEventStream';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  claimLuckyDrawWinner,
  executeLuckyDraw,
  forfeitLuckyDrawWinner,
  generateDrawRequestId,
  getLuckyDrawOverview,
  syncLocalOfflineCheckIns,
  winnerStatusLabel,
  winnerStatusTone,
} from '../../lib/luckyDrawApi';
import { getOfflinePackSummary, type OfflinePackSummary } from '../../lib/offlineCheckInStore';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { LuckyDrawOverviewView, LuckyDrawWinnerView } from '../../types/api';

function isInteractiveElementTarget(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  if (target.closest('dialog[open]')) return true;
  if ((target as HTMLElement).isContentEditable) return true;
  return Boolean(
    target.closest('input, textarea, select, button, a, summary, [role="button"], [tabindex]'),
  );
}

export function AdminLuckyDrawPresentPage() {
  const { eventId } = useParams<{ eventId: string }>();
  const { isAdmin } = useAuth();
  const prizeSelectId = useId();

  const [overview, setOverview] = useState<LuckyDrawOverviewView | null>(null);
  const [offlineSummary, setOfflineSummary] = useState<OfflinePackSummary | null>(null);
  const [selectedPrizeId, setSelectedPrizeId] = useState<string>('');
  const [revealedWinners, setRevealedWinners] = useState<LuckyDrawWinnerView[]>([]);
  const [revealEpoch, setRevealEpoch] = useState(0);
  const [liveAnnouncement, setLiveAnnouncement] = useState('');

  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [drawing, setDrawing] = useState(false);
  const [redrawing, setRedrawing] = useState(false);
  const [claiming, setClaiming] = useState(false);
  const [syncingOffline, setSyncingOffline] = useState(false);
  const [isFullscreen, setIsFullscreen] = useState(
    () => typeof document !== 'undefined' && Boolean(document.fullscreenElement),
  );

  const pendingDrawRequestsRef = useRef<Record<string, string>>({});

  useDocumentTitle(
    overview ? `Presentation: ${overview.event_title} — Lucky Draw` : 'Lucky Draw Presentation',
  );

  const applyOverviewState = useCallback((ov: LuckyDrawOverviewView, offline: OfflinePackSummary | null) => {
    setLoadError(null);
    setOverview(ov);
    setOfflineSummary(offline);
    setSelectedPrizeId((prev) => {
      if (prev && ov.prizes.some((p) => p.id === prev)) return prev;
      const firstWithSlots = ov.prizes.find((p) => p.remaining_slots > 0);
      return firstWithSlots?.id ?? ov.prizes[0]?.id ?? '';
    });
  }, []);

  const loadStage = useCallback(
    async (signal?: AbortSignal) => {
      if (!eventId) return;
      try {
        const [ov, offline] = await Promise.all([
          getLuckyDrawOverview(eventId, signal),
          getOfflinePackSummary(eventId).catch(() => null),
        ]);
        if (signal?.aborted) return;
        applyOverviewState(ov, offline);
      } catch (err) {
        if (signal?.aborted) return;
        setLoadError(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted) setLoading(false);
      }
    },
    [applyOverviewState, eventId],
  );

  useEffect(() => {
    if (!eventId) return;
    const controller = new AbortController();
    const { signal } = controller;
    void Promise.all([
      getLuckyDrawOverview(eventId, signal),
      getOfflinePackSummary(eventId).catch(() => null),
    ])
      .then(([ov, offline]) => {
        if (signal.aborted) return;
        applyOverviewState(ov, offline);
        setLoading(false);
      })
      .catch((err: unknown) => {
        if (signal.aborted) return;
        setLoadError(getFriendlyErrorMessage(err));
        setLoading(false);
      });
    return () => controller.abort();
  }, [applyOverviewState, eventId]);

  useEventStream({
    module: 'realtime.live_qa',
    topics: eventId ? [`event:${eventId}:lucky_draw`] : [],
    enabled: Boolean(eventId),
    onEvent: () => void loadStage(),
    onResync: () => void loadStage(),
  });

  useEventStream({
    module: 'realtime.checkin',
    topics: eventId ? [`event:${eventId}:checkins`] : [],
    enabled: Boolean(eventId),
    onEvent: () => void loadStage(),
    onResync: () => void loadStage(),
  });

  useEffect(() => {
    const onFullscreenChange = () => {
      setIsFullscreen(Boolean(document.fullscreenElement));
    };
    document.addEventListener('fullscreenchange', onFullscreenChange);
    return () => document.removeEventListener('fullscreenchange', onFullscreenChange);
  }, []);

  const selectedPrize = useMemo(
    () => overview?.prizes.find((p) => p.id === selectedPrizeId) ?? overview?.prizes[0] ?? null,
    [overview, selectedPrizeId],
  );

  const prizeWinners = useMemo(() => {
    if (!overview || !selectedPrize) return [];
    return overview.winners.filter((w) => w.prize_id === selectedPrize.id);
  }, [overview, selectedPrize]);

  const activeStageWinner = useMemo(() => {
    if (!selectedPrize) return null;
    const revealedMatch = revealedWinners.find((w) => w.prize_id === selectedPrize.id);
    if (revealedMatch) {
      const latest = prizeWinners.find((w) => w.winner_pid === revealedMatch.winner_pid);
      if (latest && latest.status !== 'forfeited_absent') {
        return latest;
      }
    }
    return prizeWinners.find((w) => w.status === 'won') ?? prizeWinners[0] ?? null;
  }, [prizeWinners, revealedWinners, selectedPrize]);

  const redrawTargetWinner = useMemo(() => {
    if (!selectedPrize) return null;
    if (activeStageWinner && activeStageWinner.status === 'won') {
      return activeStageWinner;
    }
    return prizeWinners.find((w) => w.status === 'won') ?? null;
  }, [activeStageWinner, prizeWinners, selectedPrize]);

  const handleToggleFullscreen = useCallback(async () => {
    setActionError(null);
    try {
      if (document.fullscreenElement) {
        await document.exitFullscreen();
      } else if (document.documentElement.requestFullscreen) {
        await document.documentElement.requestFullscreen();
      }
    } catch {
      setActionError('Fullscreen mode could not be toggled in this browser window.');
    }
  }, []);

  const handleDrawNext = useCallback(async () => {
    if (!eventId || !overview || !selectedPrize || drawing || redrawing) return;
    if (selectedPrize.remaining_slots <= 0 || selectedPrize.eligible_count <= 0) return;

    const requestId =
      pendingDrawRequestsRef.current[selectedPrize.id] ?? generateDrawRequestId();
    pendingDrawRequestsRef.current[selectedPrize.id] = requestId;

    setDrawing(true);
    setActionError(null);
    try {
      const res = await executeLuckyDraw(eventId, selectedPrize.id, {
        draw_request_id: requestId,
        count: 1,
      });
      delete pendingDrawRequestsRef.current[selectedPrize.id];
      setRevealedWinners(res.winners);
      setRevealEpoch((n) => n + 1);
      const top = res.winners[0];
      if (top) {
        setLiveAnnouncement(
          `Winner for ${top.prize_title}, Round ${top.round_number}: ${top.display_name}, Ticket ${top.ticket_suffix}.`,
        );
      }
      await loadStage();
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setDrawing(false);
    }
  }, [drawing, eventId, loadStage, overview, redrawing, selectedPrize]);

  const handleAbsentAndRedraw = useCallback(async () => {
    if (!eventId || !redrawTargetWinner || drawing || redrawing) return;
    setRedrawing(true);
    setActionError(null);
    try {
      const res = await forfeitLuckyDrawWinner(eventId, redrawTargetWinner.winner_pid, {
        reason: 'Not present in room',
        redraw_immediately: true,
        redraw_request_id: generateDrawRequestId(),
      });
      if (res.replacement_winner) {
        setRevealedWinners([res.replacement_winner]);
        setRevealEpoch((n) => n + 1);
        setLiveAnnouncement(
          `Replacement winner for ${res.replacement_winner.prize_title}, Round ${res.replacement_winner.round_number}: ${res.replacement_winner.display_name}, Ticket ${res.replacement_winner.ticket_suffix}.`,
        );
      }
      await loadStage();
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setRedrawing(false);
    }
  }, [drawing, eventId, loadStage, redrawTargetWinner, redrawing]);

  const handleMarkClaimed = async () => {
    if (!eventId || !activeStageWinner || activeStageWinner.status !== 'won') return;
    setClaiming(true);
    setActionError(null);
    try {
      await claimLuckyDrawWinner(eventId, activeStageWinner.winner_pid);
      await loadStage();
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setClaiming(false);
    }
  };

  const handleSyncOffline = async () => {
    if (!eventId) return;
    setSyncingOffline(true);
    setActionError(null);
    try {
      const { summary } = await syncLocalOfflineCheckIns(eventId);
      setOfflineSummary(summary);
      await loadStage();
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setSyncingOffline(false);
    }
  };

  const keydownActionsRef = useRef({
    handleDrawNext,
    handleAbsentAndRedraw,
    handleToggleFullscreen,
  });

  useLayoutEffect(() => {
    keydownActionsRef.current = {
      handleDrawNext,
      handleAbsentAndRedraw,
      handleToggleFullscreen,
    };
  });

  useLayoutEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey) {
        return;
      }
      if (isInteractiveElementTarget(event.target)) {
        return;
      }
      if (event.code === 'Space') {
        event.preventDefault();
        void keydownActionsRef.current.handleDrawNext();
        return;
      }
      if (event.key === 'r' || event.key === 'R') {
        event.preventDefault();
        void keydownActionsRef.current.handleAbsentAndRedraw();
        return;
      }
      if (event.key === 'f' || event.key === 'F') {
        event.preventDefault();
        void keydownActionsRef.current.handleToggleFullscreen();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  const exitHref = eventId
    ? isAdmin
      ? `/admin/events/${encodeURIComponent(eventId)}?tab=lucky-draw`
      : '/me/staff-events'
    : '/me/staff-events';

  if (loading) {
    return (
      <div className="theme-stage flex min-h-screen items-center justify-center bg-surface-inverse p-6 text-text-inverse">
        <LoadingState label="Preparing presentation stage..." />
      </div>
    );
  }

  if (loadError || !overview) {
    return (
      <div className="theme-stage flex min-h-screen flex-col items-center justify-center gap-4 bg-surface-inverse p-6 text-text-inverse">
        <Alert tone="destructive">{loadError || 'Unable to load presentation stage.'}</Alert>
        <Button asChild variant="outline">
          <Link to={exitHref}>Exit presentation</Link>
        </Button>
      </div>
    );
  }

  const eventCanDraw =
    overview.event_status === 'published' || overview.event_status === 'completed';
  const canDraw =
    Boolean(selectedPrize) &&
    eventCanDraw &&
    overview.checked_in_count > 0 &&
    (selectedPrize?.remaining_slots ?? 0) > 0 &&
    (selectedPrize?.eligible_count ?? 0) > 0 &&
    !drawing &&
    !redrawing;

  return (
    <div className="theme-stage flex min-h-screen w-full flex-col bg-surface-inverse text-text-inverse">
      {/* Screen-reader live winner announcement */}
      <div className="sr-only" role="status" aria-live="assertive" aria-atomic="true">
        {liveAnnouncement}
      </div>

      {/* Top projector bar */}
      <header className="flex flex-wrap items-center justify-between gap-3 border-b border-solid border-text-inverse/20 px-4 py-4 sm:px-8">
        <div className="min-w-0">
          <div className="text-xs font-medium uppercase tracking-widest text-text-inverse/70">
            Lucky Draw Presentation Stage
          </div>
          <h1 className="m-0 mt-1 truncate text-lg font-semibold text-text-inverse sm:text-xl">
            {overview.event_title}
          </h1>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {selectedPrize ? (
            <>
              <Badge className="border-text-inverse/30 bg-text-inverse/10 text-text-inverse">
                Remaining: {selectedPrize.remaining_slots} of {selectedPrize.quantity}
              </Badge>
              <Badge className="border-text-inverse/30 bg-text-inverse/10 text-text-inverse">
                Eligible checked-in pool: {selectedPrize.eligible_count}
              </Badge>
            </>
          ) : null}

          <Button
            size="sm"
            variant="outline"
            onClick={() => void loadStage()}
            aria-label="Refresh pool"
          >
            <RefreshCw className="size-4" aria-hidden="true" />
            Refresh
          </Button>
          <Button size="sm" variant="outline" onClick={() => void handleToggleFullscreen()}>
            {isFullscreen ? (
              <>
                <Minimize2 className="size-4" aria-hidden="true" />
                Exit fullscreen
              </>
            ) : (
              <>
                <Maximize2 className="size-4" aria-hidden="true" />
                Fullscreen
              </>
            )}
          </Button>
          <Button asChild size="sm" variant="secondary">
            <Link to={exitHref}>
              <ArrowLeft className="size-4" aria-hidden="true" />
              Exit presentation
            </Link>
          </Button>
        </div>
      </header>

      {/* Center reveal stage */}
      <div className="mx-auto flex w-full max-w-5xl flex-1 flex-col items-center justify-center gap-6 px-4 py-8 sm:px-8">
        {offlineSummary && offlineSummary.pendingSyncCount > 0 ? (
          <div className="w-full max-w-2xl">
            <Alert
              tone="warning"
              title="Local offline check-ins pending sync"
              action={
                <Button
                  size="sm"
                  variant="outline"
                  loading={syncingOffline}
                  onClick={() => void handleSyncOffline()}
                >
                  Sync {offlineSummary.pendingSyncCount} check-ins
                </Button>
              }
            >
              Upload queued check-ins so everyone admitted offline is included in the draw pool.
            </Alert>
          </div>
        ) : null}

        {overview.checked_in_count === 0 ? (
          <div className="w-full max-w-2xl">
            <Alert tone="info">
              No verified check-ins recorded yet. Check in attendees before drawing on stage.
            </Alert>
          </div>
        ) : null}

        {actionError ? (
          <div className="w-full max-w-2xl">
            <Alert tone="destructive">{actionError}</Alert>
          </div>
        ) : null}

        {!selectedPrize ? (
          <div className="w-full max-w-2xl rounded-xl border border-solid border-text-inverse/25 bg-text-inverse/5 p-8 text-center">
            <p className="m-0 text-xl font-semibold text-text-inverse">
              No prize categories configured yet
            </p>
            <p className="mt-2 mb-0 text-sm text-text-inverse/75">
              Add a prize category in the Lucky Draw tab first, then return here to run the live
              projector reveal.
            </p>
          </div>
        ) : drawing || redrawing ? (
          <div className="lucky-draw-rolling w-full max-w-3xl rounded-2xl border border-solid border-text-inverse/40 bg-text-inverse/10 px-6 py-12 text-center">
            <Sparkles className="mx-auto mb-4 size-10 text-text-inverse" aria-hidden="true" />
            <div className="text-xs font-medium uppercase tracking-widest text-text-inverse/75">
              {selectedPrize.title}
            </div>
            <div className="mt-4 text-3xl font-bold tracking-tight text-text-inverse sm:text-5xl">
              Selecting checked-in winner…
            </div>
          </div>
        ) : activeStageWinner ? (
          <article
            key={`${activeStageWinner.winner_pid}:${revealEpoch}`}
            className="lucky-draw-reveal w-full max-w-3xl rounded-2xl border border-solid border-text-inverse/35 bg-surface-base p-6 text-center text-text-default shadow-card sm:p-12"
          >
            <div className="inline-flex flex-wrap items-center justify-center gap-2">
              <Badge tone="ink">{activeStageWinner.prize_title}</Badge>
              <Badge tone="outline">Round #{activeStageWinner.round_number}</Badge>
              <StatusPill tone={winnerStatusTone(activeStageWinner.status)}>
                {winnerStatusLabel(activeStageWinner.status)}
              </StatusPill>
            </div>

            <div className="mt-6 text-3xl font-bold tracking-tight text-text-strong wrap-anywhere sm:text-6xl">
              {activeStageWinner.display_name}
            </div>

            <div className="mt-4 inline-flex items-center gap-2 rounded-lg border border-solid border-border-default bg-surface-muted px-4 py-2 font-mono text-lg font-semibold text-text-strong sm:text-2xl">
              Ticket …{activeStageWinner.ticket_suffix}
            </div>

            <p className="mt-5 mb-0 text-sm text-text-muted">
              Selected fairly via CSPRNG from {activeStageWinner.eligible_pool_size} eligible
              checked-in attendee{activeStageWinner.eligible_pool_size === 1 ? '' : 's'}
            </p>

            {activeStageWinner.status === 'won' ? (
              <div className="mt-6 flex flex-wrap items-center justify-center gap-3">
                <Button
                  variant="outline"
                  loading={claiming}
                  onClick={() => void handleMarkClaimed()}
                >
                  <CheckCircle2 className="size-4" aria-hidden="true" />
                  Mark claimed
                </Button>
                <Button
                  variant="destructive-outline"
                  onClick={() => void handleAbsentAndRedraw()}
                >
                  <RotateCcw className="size-4" aria-hidden="true" />
                  Mark absent & redraw (R)
                </Button>
              </div>
            ) : null}
          </article>
        ) : (
          <div className="w-full max-w-3xl rounded-2xl border border-solid border-text-inverse/25 bg-text-inverse/5 px-6 py-12 text-center sm:p-12">
            <div className="text-xs font-medium uppercase tracking-widest text-text-inverse/75">
              Ready for draw
            </div>
            <div className="mt-3 text-3xl font-bold tracking-tight text-text-inverse sm:text-5xl">
              {selectedPrize.title}
            </div>
            <p className="mt-4 mb-0 text-base text-text-inverse/80">
              Press <kbd className="rounded border border-text-inverse/40 px-2 py-0.5 font-mono text-sm">Space</kbd>{' '}
              or click <strong>Draw Winner</strong> to select from {selectedPrize.eligible_count}{' '}
              eligible checked-in attendees.
            </p>
          </div>
        )}
      </div>

      {/* Bottom stage control bar + recent winners strip */}
      <footer className="border-t border-solid border-text-inverse/20 bg-surface-inverse/50 px-4 py-4 sm:px-8">
        <div className="mx-auto flex max-w-6xl flex-col gap-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex flex-wrap items-center gap-3">
              <label htmlFor={prizeSelectId} className="text-sm font-medium text-text-inverse/90">
                Prize
              </label>
              <NativeSelect
                id={prizeSelectId}
                className="min-w-52 bg-surface-base text-text-strong"
                value={selectedPrize?.id ?? ''}
                onChange={(e) => setSelectedPrizeId(e.target.value)}
              >
                {overview.prizes.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.title} ({p.remaining_slots}/{p.quantity} left)
                  </option>
                ))}
              </NativeSelect>
            </div>

            <div className="flex flex-wrap items-center gap-3">
              <span className="text-xs text-text-inverse/70">
                Shortcuts: Space draw · R absent & redraw · F fullscreen
              </span>
              <Button
                variant="outline"
                disabled={!redrawTargetWinner || drawing || redrawing}
                loading={redrawing}
                onClick={() => void handleAbsentAndRedraw()}
              >
                <RotateCcw className="size-4" aria-hidden="true" />
                Mark absent & redraw (R)
              </Button>
              <Button
                variant="outline"
                disabled={!canDraw}
                loading={drawing}
                onClick={() => void handleDrawNext()}
              >
                <Sparkles className="size-4" aria-hidden="true" />
                Draw Winner (Space)
              </Button>
            </div>
          </div>

          {prizeWinners.length > 0 ? (
            <ul className="m-0 flex list-none flex-wrap gap-2 p-0" aria-label="Recent prize winners">
              {prizeWinners.slice(0, 6).map((w) => (
                <li
                  key={w.winner_pid}
                  className="inline-flex items-center gap-2 rounded-lg border border-solid border-text-inverse/25 bg-text-inverse/10 px-3 py-1.5 text-xs text-text-inverse"
                >
                  <span className="font-mono text-text-inverse/75">#{w.round_number}</span>
                  <span className="font-semibold">{w.display_name}</span>
                  <span className="font-mono text-text-inverse/75">…{w.ticket_suffix}</span>
                  <span className="rounded bg-text-inverse/15 px-1.5 py-0.5 text-[11px]">
                    {winnerStatusLabel(w.status)}
                  </span>
                </li>
              ))}
            </ul>
          ) : null}
        </div>
      </footer>
    </div>
  );
}

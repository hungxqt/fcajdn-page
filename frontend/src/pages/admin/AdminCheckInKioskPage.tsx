import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { createPortal } from 'react-dom';
import { Link, useNavigate, useSearchParams } from 'react-router-dom';
import {
  ArrowLeft,
  CloudOff,
  Lock,
  LockOpen,
  Search,
  Settings,
  Wifi,
} from 'lucide-react';
import { BadgeSheetRenderer } from '@/components/admin/badges/BadgeSheetRenderer';
import { QrScannerPanel } from '@/components/check-in/QrScannerPanel';
import { Alert } from '@/components/ui/Alert';
import { Button } from '@/components/ui/Button';
import { Badge } from '@/components/ui/Card';
import { LoadingState } from '@/components/ui/Feedback';
import { LiveStatusBadge } from '@/components/ui/LiveStatusBadge';
import { toast } from '@/components/ui/shadcn/toast';
import { useAuth } from '@/context/AuthContext';
import { useRealtime } from '@/context/RealtimeContext';
import { useEventStream } from '@/hooks/useEventStream';
import {
  ApiError,
  apiFetch,
  getEventCheckInPack,
} from '@/lib/api';
import {
  getCheckInErrorMessage,
  getFriendlyErrorMessage,
  isUncertainCheckInError,
} from '@/lib/errors';
import { formatEventDateTime } from '@/lib/format';
import {
  getKioskConfig,
  getSingleEventBadge,
  lockKioskSession,
} from '@/lib/kioskApi';
import {
  countOwnPending,
  deleteOfflinePack,
  getOwnPendingSummary,
  loadOfflinePack,
  saveOfflinePack,
  verifyOfflineCredential,
  type OfflinePackSummary,
} from '@/lib/offlineCheckInStore';
import { syncOwnPendingCheckIns } from '@/lib/offlineSync';
import { isValidTicketQrPayload, normalizeTicketIdInput } from '@/lib/tickets';
import { useDocumentTitle } from '@/lib/useDocumentTitle';
import type {
  BadgeItemView,
  CheckInCredential,
  CheckInProgressView,
  CheckInResponse,
  KioskConfigView,
} from '@/types/api';
import { KioskLockModal } from './check-in/KioskLockModal';
import { KioskManualLookupModal } from './check-in/KioskManualLookupModal';
import {
  KioskResultOverlay,
  type KioskBadgePrintTarget,
  type KioskResultState,
} from './check-in/KioskResultOverlay';
import { KioskSettingsModal } from './check-in/KioskSettingsModal';

function parseScannedPayload(raw: string): CheckInCredential | null {
  const trimmed = raw.trim();
  if (isValidTicketQrPayload(trimmed)) {
    return { method: 'qr', qr_payload: trimmed };
  }
  const normalized = normalizeTicketIdInput(trimmed);
  if (normalized) {
    return { method: 'manual', ticket_id: normalized };
  }
  return null;
}

export function AdminCheckInKioskPage() {
  const [searchParams, setSearchParams] = useSearchParams();
  const { kioskLockedEventId } = useAuth();
  const urlEventId = searchParams.get('event')?.trim() || '';
  const eventId = kioskLockedEventId || urlEventId;

  useDocumentTitle('Check-In Kiosk');

  useEffect(() => {
    if (kioskLockedEventId && urlEventId !== kioskLockedEventId) {
      setSearchParams({ event: kioskLockedEventId }, { replace: true });
    }
  }, [kioskLockedEventId, urlEventId, setSearchParams]);

  if (!eventId) {
    return (
      <div className="mx-auto flex max-w-2xl flex-col gap-4 p-8">
        <Alert tone="info">Select an event from the Check-In Console to launch kiosk mode.</Alert>
        <Button asChild variant="primary" className="min-h-ext-48 w-fit">
          <Link to="/admin/check-in">Go to Check-in Console</Link>
        </Button>
      </div>
    );
  }

  return <AdminCheckInKioskBody key={eventId} eventId={eventId} />;
}

function AdminCheckInKioskBody({ eventId }: { eventId: string }) {
  const navigate = useNavigate();
  const { user, kioskLockedEventId, setKioskLockedEventId, logout } = useAuth();
  const { status: sseStatus, isModuleEnabled } = useRealtime();
  const checkInRealtimeEnabled = isModuleEnabled('realtime.checkin');

  const [config, setConfig] = useState<KioskConfigView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [progress, setProgress] = useState<CheckInProgressView | null>(null);
  const [browserOffline, setBrowserOffline] = useState(
    typeof navigator !== 'undefined' ? !navigator.onLine : false,
  );
  const [packSummary, setPackSummary] = useState<OfflinePackSummary | null>(null);
  const [pendingSyncCount, setPendingSyncCount] = useState(0);

  const [submitting, setSubmitting] = useState(false);
  const [manualInput, setManualInput] = useState('');
  const [overlay, setOverlay] = useState<{
    state: KioskResultState;
    secondsLeft: number;
    shownSeq: number;
  } | null>(null);
  const [liveAnnouncement, setLiveAnnouncement] = useState('');

  const [lookupOpen, setLookupOpen] = useState(false);
  const [lockModalOpen, setLockModalOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);

  const [badgePrinting, setBadgePrinting] = useState(false);
  const [singleBadge, setSingleBadge] = useState<BadgeItemView | null>(null);

  const scannerRef = useRef<HTMLInputElement | null>(null);
  const wedgeBufferRef = useRef('');
  const wedgeTimerRef = useRef<number | null>(null);
  const overlayShownRef = useRef(0);

  const isSessionLocked = Boolean(
    kioskLockedEventId || config?.session_locked_to_event,
  );

  useEffect(() => {
    const onOnline = () => setBrowserOffline(false);
    const onOffline = () => setBrowserOffline(true);
    window.addEventListener('online', onOnline);
    window.addEventListener('offline', onOffline);
    return () => {
      window.removeEventListener('online', onOnline);
      window.removeEventListener('offline', onOffline);
    };
  }, []);

  const refreshPackAndProgress = useCallback(
    async (targetEventId: string) => {
      try {
        const [cached, pending] = await Promise.all([
          loadOfflinePack(targetEventId),
          countOwnPending(targetEventId),
        ]);
        setPendingSyncCount(pending);
        setPackSummary(cached?.summary ?? null);

        if (navigator.onLine) {
          const [packRes, progressRes] = await Promise.allSettled([
            getEventCheckInPack(targetEventId),
            apiFetch<CheckInProgressView>(
              `/api/v1/admin/events/${encodeURIComponent(targetEventId)}/check-ins/progress`,
            ),
          ]);
          if (packRes.status === 'fulfilled') {
            const summary = await saveOfflinePack(packRes.value);
            setPackSummary(summary);
          } else if (
            packRes.reason instanceof ApiError &&
            (packRes.reason.code === 'check_in_window_closed' ||
              packRes.reason.status === 403 ||
              packRes.reason.status === 404)
          ) {
            // The attendee list only; pending check-ins end on the sync endpoint's answer (A1).
            await deleteOfflinePack(targetEventId);
            setPackSummary(null);
          }
          if (progressRes.status === 'fulfilled') {
            setProgress(progressRes.value);
          }
        }
      } catch {
        // Non-blocking refresh errors keep active kiosk scanning responsive.
      }
    },
    [],
  );

  useEffect(() => {
    const controller = new AbortController();
    void getKioskConfig(eventId, controller.signal)
      .then((cfg) => {
        setConfig(cfg);
        setLoadError(null);
        if (cfg.session_locked_to_event && !kioskLockedEventId) {
          setKioskLockedEventId(cfg.event.id);
        }
        void refreshPackAndProgress(eventId);
      })
      .catch((err) => {
        if ((err as Error)?.name === 'AbortError') return;
        setLoadError(getFriendlyErrorMessage(err));
      })
      .finally(() => {
        if (!controller.signal.aborted) {
          setLoading(false);
        }
      });
    return () => controller.abort();
  }, [eventId, kioskLockedEventId, refreshPackAndProgress, setKioskLockedEventId]);

  const syncOutboxIfNeeded = useCallback(async () => {
    if (!eventId || !navigator.onLine) return;
    try {
      // The signed-in account's own pending check-ins of this event (ADR 3.10.5).
      const run = await syncOwnPendingCheckIns({ eventId });
      const result = run.events.find((event) => event.eventId === eventId);
      setPendingSyncCount(await countOwnPending(eventId));
      if (!result) return;
      const cached = await loadOfflinePack(eventId);
      setPackSummary(cached?.summary ?? null);
      if (result.report?.summary) {
        // Refresh full progress counters after reconciliation.
        const freshProgress = await apiFetch<CheckInProgressView>(
          `/api/v1/admin/events/${encodeURIComponent(eventId)}/check-ins/progress`,
        );
        setProgress(freshProgress);
      }
    } catch {
      // Next background interval will retry outbox reconciliation.
    }
  }, [eventId]);

  // Background outbox sync every 30s and on online transitions; fall back to refreshing progress when SSE is disconnected.
  useEffect(() => {
    if (!eventId) return;
    const onOnline = () => {
      void syncOutboxIfNeeded();
      void refreshPackAndProgress(eventId);
    };
    window.addEventListener('online', onOnline);
    const interval = window.setInterval(() => {
      void syncOutboxIfNeeded();
      if (checkInRealtimeEnabled && sseStatus !== 'live' && document.visibilityState !== 'hidden') {
        void refreshPackAndProgress(eventId);
      }
    }, 30_000);
    return () => {
      window.removeEventListener('online', onOnline);
      window.clearInterval(interval);
    };
  }, [checkInRealtimeEnabled, eventId, refreshPackAndProgress, sseStatus, syncOutboxIfNeeded]);

  useEventStream({
    module: 'realtime.checkin',
    topics: [`event:${eventId}:checkins`],
    enabled: Boolean(eventId),
    onEvent: () => void refreshPackAndProgress(eventId),
    onResync: () => void refreshPackAndProgress(eventId),
  });

  // Privacy shielding: wipe displayed attendee PII immediately if kiosk tab is hidden or app switches.
  useEffect(() => {
    const clearDisplayedPii = () => {
      if (document.visibilityState === 'hidden') {
        setOverlay(null);
        setLookupOpen(false);
        setLiveAnnouncement('');
      }
    };
    const onPageHide = () => {
      setOverlay(null);
      setLookupOpen(false);
    };
    document.addEventListener('visibilitychange', clearDisplayedPii);
    window.addEventListener('pagehide', onPageHide);
    return () => {
      document.removeEventListener('visibilitychange', clearDisplayedPii);
      window.removeEventListener('pagehide', onPageHide);
    };
  }, []);

  // Configurable auto-reset timer (paused while badge printing dialog is active).
  const overlayShownSeq = overlay?.shownSeq ?? null;
  useEffect(() => {
    if (overlayShownSeq === null || badgePrinting) return;
    const interval = window.setInterval(() => {
      setOverlay((prev) => {
        if (!prev || prev.shownSeq !== overlayShownSeq) return prev;
        if (prev.secondsLeft <= 1) return null;
        return { ...prev, secondsLeft: prev.secondsLeft - 1 };
      });
    }, 1000);
    return () => window.clearInterval(interval);
  }, [overlayShownSeq, badgePrinting]);

  const defaultDwellSeconds = config?.auto_reset_seconds ?? 4;
  const operatorId = user?.id ?? 'kiosk';
  const operatorName = user?.name ?? 'Kiosk Operator';

  const showAdmittedOutcome = useCallback(
    (res: CheckInResponse, offlineQueued: boolean, explicitParticipationId?: string | null) => {
      const kind = res.result === 'checked_in' ? 'admitted' : 'already';
      overlayShownRef.current += 1;
      setOverlay({
        state: {
          kind,
          participantName: res.participant.name,
          participationType: res.participant.type,
          participationId: explicitParticipationId ?? null,
          checkInId: offlineQueued ? null : res.check_in.id,
          offlineQueued,
          checkedInAt: res.check_in.checked_in_at,
        },
        secondsLeft: defaultDwellSeconds,
        shownSeq: overlayShownRef.current,
      });
      setLiveAnnouncement(
        kind === 'admitted'
          ? `Checked in ${res.participant.name}`
          : `${res.participant.name} was already checked in`,
      );
    },
    [defaultDwellSeconds],
  );

  const showErrorOutcome = useCallback(
    (message: string) => {
      overlayShownRef.current += 1;
      setOverlay({
        state: { kind: 'error', message },
        secondsLeft: defaultDwellSeconds,
        shownSeq: overlayShownRef.current,
      });
      setLiveAnnouncement(message);
    },
    [defaultDwellSeconds],
  );

  const submitCredential = useCallback(
    async (credential: CheckInCredential) => {
      if (!eventId || submitting) return;
      setSubmitting(true);
      try {
        if (!navigator.onLine) {
          const offlineRes = await verifyOfflineCredential(eventId, credential, {
            id: operatorId,
            name: operatorName,
          });
          if (offlineRes.kind === 'verified') {
            setPendingSyncCount(await countOwnPending(eventId));
            showAdmittedOutcome(offlineRes.response, true);
          } else {
            showErrorOutcome(offlineRes.message);
          }
          return;
        }

        const res = await apiFetch<CheckInResponse>(
          `/api/v1/admin/events/${encodeURIComponent(eventId)}/check-ins`,
          {
            method: 'POST',
            body: credential,
            retryOnTransient: false,
          },
        );
        showAdmittedOutcome(res, false);
        void apiFetch<CheckInProgressView>(
          `/api/v1/admin/events/${encodeURIComponent(eventId)}/check-ins/progress`,
        )
          .then((p) => setProgress(p))
          .catch(() => {});
      } catch (err) {
        if (isUncertainCheckInError(err)) {
          const offlineRes = await verifyOfflineCredential(eventId, credential, {
            id: operatorId,
            name: operatorName,
          });
          if (offlineRes.kind === 'verified') {
            setPendingSyncCount(await countOwnPending(eventId));
            showAdmittedOutcome(offlineRes.response, true);
            return;
          }
        }
        if (err instanceof ApiError && err.code === 'kiosk_session_locked') {
          setKioskLockedEventId(eventId);
        }
        showErrorOutcome(getCheckInErrorMessage(err));
      } finally {
        setSubmitting(false);
        setManualInput('');
      }
    },
    [
      eventId,
      submitting,
      operatorId,
      operatorName,
      showAdmittedOutcome,
      showErrorOutcome,
      setKioskLockedEventId,
    ],
  );

  const admitParticipation = useCallback(
    async (participationId: string) => {
      if (!eventId || submitting) return;
      setSubmitting(true);
      try {
        const res = await apiFetch<CheckInResponse>(
          `/api/v1/admin/events/${encodeURIComponent(eventId)}/check-in/participations/${encodeURIComponent(participationId)}`,
          { method: 'POST', retryOnTransient: false },
        );
        setLookupOpen(false);
        showAdmittedOutcome(res, false, participationId);
      } catch (err) {
        showErrorOutcome(getCheckInErrorMessage(err));
      } finally {
        setSubmitting(false);
      }
    },
    [eventId, submitting, showAdmittedOutcome, showErrorOutcome],
  );

  // Keyboard-wedge hardware scanner capture when modals/inputs aren't focused.
  useEffect(() => {
    if (!eventId || lookupOpen || lockModalOpen || settingsOpen) return;

    const handleKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName?.toLowerCase();
      if (tag === 'input' || tag === 'textarea' || tag === 'select' || target?.isContentEditable) {
        return;
      }
      if (e.ctrlKey || e.metaKey || e.altKey) return;

      if (e.key === 'Enter') {
        const captured = wedgeBufferRef.current.trim();
        wedgeBufferRef.current = '';
        if (wedgeTimerRef.current !== null) {
          window.clearTimeout(wedgeTimerRef.current);
          wedgeTimerRef.current = null;
        }
        if (captured.length >= 20) {
          const parsed = parseScannedPayload(captured);
          if (parsed) {
            void submitCredential(parsed);
          } else {
            showErrorOutcome('The scanned ticket code format is invalid.');
          }
        }
        return;
      }

      if (e.key.length === 1) {
        wedgeBufferRef.current = `${wedgeBufferRef.current}${e.key}`.slice(0, 64);
        if (wedgeTimerRef.current !== null) window.clearTimeout(wedgeTimerRef.current);
        wedgeTimerRef.current = window.setTimeout(() => {
          wedgeBufferRef.current = '';
          wedgeTimerRef.current = null;
        }, 120);
      }
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => {
      window.removeEventListener('keydown', handleKeyDown);
      if (wedgeTimerRef.current !== null) {
        window.clearTimeout(wedgeTimerRef.current);
        wedgeTimerRef.current = null;
      }
    };
  }, [eventId, lookupOpen, lockModalOpen, settingsOpen, submitCredential, showErrorOutcome]);

  const handleManualSubmit = (e: FormEvent) => {
    e.preventDefault();
    const parsed = parseScannedPayload(manualInput);
    if (!parsed) {
      showErrorOutcome('Enter a valid 20-character hexadecimal ticket code or EH1 QR payload.');
      return;
    }
    void submitCredential(parsed);
  };

  const handleLockKiosk = async () => {
    if (!eventId) return;
    setLoadError(null);
    try {
      const res = await lockKioskSession(eventId);
      setKioskLockedEventId(res.locked_event_id);
      setConfig((prev) => (prev ? { ...prev, session_locked_to_event: true } : prev));
    } catch (err) {
      setLoadError(getFriendlyErrorMessage(err));
    }
  };

  const handlePrintSingleBadge = async (target: KioskBadgePrintTarget) => {
    if (!eventId) return;
    setBadgePrinting(true);
    try {
      const res = await getSingleEventBadge(
        eventId,
        target,
        config?.default_badge_layout,
      );
      const badge = res.data[0];
      if (!badge) {
        showErrorOutcome('Badge record was not found for this guest.');
        setBadgePrinting(false);
        return;
      }
      setSingleBadge(badge);

      const finishPrint = () => {
        setSingleBadge(null);
        setBadgePrinting(false);
        setOverlay(null);
        window.removeEventListener('afterprint', finishPrint);
      };
      window.addEventListener('afterprint', finishPrint, { once: true });
      window.setTimeout(() => {
        window.print();
        window.setTimeout(finishPrint, 300);
      }, 60);
    } catch (err) {
      setBadgePrinting(false);
      showErrorOutcome(getFriendlyErrorMessage(err));
    }
  };

  return (
    <div className="mx-auto flex min-h-screen max-w-5xl flex-col gap-6 px-4 py-6 sm:px-8">
      <div className="sr-only" aria-live="assertive" role="status">
        {liveAnnouncement}
      </div>

      <header className="flex flex-wrap items-center justify-between gap-4 border-x-0 border-t-0 border-b border-solid border-border-default pb-4">
        <div className="min-w-0 space-y-1">
          <div className="flex flex-wrap items-center gap-2">
            <Badge tone={isSessionLocked ? 'ink' : 'outline'}>
              {isSessionLocked ? 'Kiosk Locked' : 'Kiosk Preview (Unlocked)'}
            </Badge>
            <LiveStatusBadge module="realtime.checkin" showWhenPaused={false} />
            <Badge tone="neutral">
              {browserOffline ? (
                <span className="inline-flex items-center gap-1">
                  <CloudOff className="size-3.5" aria-hidden="true" /> Offline cache mode
                </span>
              ) : (
                <span className="inline-flex items-center gap-1">
                  <Wifi className="size-3.5" aria-hidden="true" /> Online
                </span>
              )}
            </Badge>
            {packSummary ? (
              <Badge tone="neutral" className="tabular-nums">
                Cache ready ({packSummary.totalEntries})
              </Badge>
            ) : null}
            {pendingSyncCount > 0 ? (
              <Badge tone="ink" className="tabular-nums">
                {pendingSyncCount} pending sync
              </Badge>
            ) : null}
          </div>
          <h1 className="ui-m-0 text-2xl font-bold text-text-inverse sm:text-3xl">
            {config?.event.title ?? 'Event Check-In Kiosk'}
          </h1>
          {progress ? (
            <p className="ui-m-0 text-sm opacity-80 tabular-nums">
              Checked in: {progress.checked_in_attendees + progress.checked_in_speakers} /{' '}
              {progress.confirmed_attendees + progress.approved_speakers}
            </p>
          ) : null}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {!isSessionLocked ? (
            <>
              <Button asChild variant="outline" className="min-h-ext-48 bg-surface-base text-text-strong">
                <Link to={`/admin/check-in?event=${encodeURIComponent(eventId)}`}>
                  <ArrowLeft className="size-4" aria-hidden="true" />
                  Exit kiosk
                </Link>
              </Button>
              {user?.role === 'admin' ? (
                <Button
                  type="button"
                  variant="outline"
                  className="min-h-ext-48 bg-surface-base text-text-strong"
                  onClick={() => setSettingsOpen(true)}
                >
                  <Settings className="size-4" aria-hidden="true" />
                  Settings
                </Button>
              ) : null}
              <Button
                type="button"
                variant="primary"
                className="min-h-ext-48 px-5"
                disabled={!config?.has_exit_pin}
                onClick={handleLockKiosk}
              >
                <Lock className="size-4" aria-hidden="true" />
                Lock kiosk
              </Button>
            </>
          ) : (
            <Button
              type="button"
              variant="outline"
              className="min-h-ext-48 bg-surface-base px-5 text-text-strong"
              onClick={() => setLockModalOpen(true)}
            >
              <LockOpen className="size-4" aria-hidden="true" />
              Unlock kiosk
            </Button>
          )}
        </div>
      </header>

      {loadError ? <Alert tone="destructive">{loadError}</Alert> : null}
      {loading ? <LoadingState label="Preparing kiosk mode…" /> : null}

      {!loading && config && !config.has_exit_pin ? (
        <Alert tone="info">
          No kiosk exit PIN has been configured for this event yet.
          {user?.role === 'admin'
            ? ' Open Settings to set a 6 to 8 digit PIN before locking this device.'
            : ' Ask an organizer to configure a kiosk exit PIN before locking this device.'}
        </Alert>
      ) : null}

      {!loading && config ? (
        <div className="grid flex-1 gap-6 lg:grid-cols-12">
          <div className="flex flex-col gap-5 lg:col-span-7">
            {overlay ? (
              <KioskResultOverlay
                result={overlay.state}
                secondsLeft={overlay.secondsLeft}
                allowBadgePrint={config.allow_badge_print}
                printingBadge={badgePrinting}
                onPrintBadge={handlePrintSingleBadge}
                onDismiss={() => setOverlay(null)}
              />
            ) : (
              <section className="flex flex-col gap-4 rounded-xl border border-solid border-border-default bg-surface-base p-6 text-text-default shadow-card">
                <h2 className="ui-m-0 text-2xl font-bold text-text-strong">
                  Scan your ticket QR code
                </h2>
                <p className="ui-m-0 text-sm text-text-muted">
                  Hold your badge or phone QR code in front of the camera or hardware scanner.
                </p>
                <QrScannerPanel
                  enabled={!lookupOpen && !lockModalOpen && !settingsOpen}
                  continuous
                  onDecoded={(payload) => {
                    const parsed = parseScannedPayload(payload);
                    if (!parsed) {
                      showErrorOutcome('The scanned QR payload is not a valid ticket.');
                      return false;
                    }
                    void submitCredential(parsed);
                    return true;
                  }}
                  onInvalidCode={() => showErrorOutcome('The scanned QR code is invalid.')}
                />
              </section>
            )}
          </div>

          <aside className="flex flex-col gap-4 lg:col-span-5">
            <section className="flex flex-col gap-3 rounded-xl border border-solid border-border-default bg-surface-base p-6 text-text-default shadow-card">
              <h2 className="ui-m-0 text-lg font-semibold text-text-strong">
                Ticket code or scanner input
              </h2>
              <form onSubmit={handleManualSubmit} className="flex flex-col gap-3">
                <label htmlFor="kiosk-manual-ticket-input" className="text-sm text-text-muted">
                  Focus here for USB barcode scanner or type 20-char ticket code
                </label>
                <input
                  ref={scannerRef}
                  id="kiosk-manual-ticket-input"
                  type="text"
                  autoComplete="off"
                  value={manualInput}
                  onChange={(e) => setManualInput(e.target.value)}
                  placeholder="ABCD-1234-EF56-7890-ABCD"
                  className="h-12 rounded-md border border-solid border-border-default bg-surface-base px-3 font-mono text-base uppercase text-text-strong"
                />
                <Button
                  type="submit"
                  variant="primary"
                  className="min-h-ext-48 w-full text-base"
                  disabled={submitting || !manualInput.trim()}
                >
                  {submitting ? 'Checking in…' : 'Check in ticket'}
                </Button>
              </form>
            </section>

            {config.allow_manual_lookup ? (
              <section className="flex flex-col gap-3 rounded-xl border border-solid border-border-default bg-surface-base p-6 text-text-default shadow-card">
                <h2 className="ui-m-0 text-lg font-semibold text-text-strong">
                  Forgot your ticket?
                </h2>
                <p className="ui-m-0 text-sm text-text-muted">
                  Look up your registration by name with privacy masking.
                </p>
                <Button
                  type="button"
                  variant="outline"
                  className="min-h-ext-48 w-full text-base"
                  onClick={() => setLookupOpen(true)}
                >
                  <Search className="size-5" aria-hidden="true" />
                  Find guest by name
                </Button>
              </section>
            ) : null}
          </aside>
        </div>
      ) : null}

      <KioskManualLookupModal
        open={lookupOpen}
        eventId={eventId}
        isOffline={browserOffline}
        submitting={submitting}
        onClose={() => setLookupOpen(false)}
        onAdmitParticipation={admitParticipation}
      />

      {config ? (
        <KioskLockModal
          open={lockModalOpen}
          eventId={eventId}
          eventTitle={config.event.title}
          onClose={() => setLockModalOpen(false)}
          onUnlocked={async (clearOfflineCache) => {
            if (clearOfflineCache) {
              // The attendee list only: pending check-ins stay with their owner (ADR 3.10.8, R7).
              await deleteOfflinePack(eventId);
              setPackSummary(null);
            }
            setKioskLockedEventId(null);
            setConfig((prev) => (prev ? { ...prev, session_locked_to_event: false } : prev));
            setLockModalOpen(false);
            navigate(`/admin/check-in?event=${encodeURIComponent(eventId)}`);
          }}
          onClearOfflineAndLogout={async () => {
            await deleteOfflinePack(eventId);
            setPackSummary(null);
            // Online, pending check-ins sync before the sign-out; whatever stays is kept for this
            // account and the kiosk says so (ADR 3.10.8).
            if (navigator.onLine && (await countOwnPending()) > 0) {
              await syncOwnPendingCheckIns().catch(() => undefined);
            }
            const waiting = await getOwnPendingSummary();
            if (waiting.count > 0) {
              const noun = waiting.count === 1 ? 'check-in stays' : 'check-ins stay';
              const deadline = waiting.syncClosesAt ? `, before ${formatEventDateTime(waiting.syncClosesAt)}` : '';
              toast.info(`${waiting.count} ${noun} on this device for this account until it signs in again${deadline}.`);
            }
            setKioskLockedEventId(null);
            setLockModalOpen(false);
            try {
              const result = await logout({ skipOfflineGuard: true });
              // `superseded`: this browser holds another account; the transition overlay takes over.
              if (result === 'signed_out') navigate('/login');
            } catch (err) {
              toast.error(getFriendlyErrorMessage(err));
            }
          }}
        />
      ) : null}

      <KioskSettingsModal
        open={settingsOpen}
        eventId={eventId}
        eventTitle={config?.event.title ?? 'Event'}
        initialConfig={config}
        onClose={() => setSettingsOpen(false)}
        onSaved={(saved) => setConfig(saved)}
      />

      {singleBadge && config && typeof document !== 'undefined'
        ? createPortal(
            <BadgeSheetRenderer
              badges={[singleBadge]}
              eventTitle={config.event.title}
              layout={config.default_badge_layout}
              portalMode
            />,
            document.body,
          )
        : null}
    </div>
  );
}

import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Button } from '../../components/ui/Button';
import { cn } from '../../lib/utils';
import { Mic, Ticket, History } from 'lucide-react';
import { AccountFrame } from '../../components/me/AccountFrame';
import { ParticipationHistory } from '../../components/me/ParticipationHistory';
import { CancelRegistrationModal } from '../../components/participations/CancelRegistrationModal';
import {
  RegistrationsTab,
  type RegistrationFilterStatus,
  type RegistrationSortOption,
  type RegistrationTimeFilter,
} from '../../components/participations/RegistrationsTab';
import {
  SubmissionsTab,
  type SubmissionSortOption,
  type SubmissionTimeFilter,
} from '../../components/participations/SubmissionsTab';
import { apiFetch } from '../../lib/api';
import { downloadEventIcs } from '../../lib/calendarIcs';
import { getFriendlyErrorMessage } from '../../lib/errors';
import type { ListResponse, RegistrationView, SpeakerSubmissionView } from '../../types/api';

export function MyParticipationsPage({
  defaultTab = 'registrations',
}: {
  defaultTab?: 'registrations' | 'submissions';
}) {
  const [searchParams, setSearchParams] = useSearchParams();
  const requestedTab = searchParams.get('tab');
  const activeTab: 'registrations' | 'submissions' | 'history' =
    requestedTab === 'submissions' || requestedTab === 'history' || requestedTab === 'registrations'
      ? requestedTab
      : defaultTab;

  // Attendee registrations filters & state
  const [regStatus, setRegStatus] = useState<RegistrationFilterStatus>('all');
  const [regTime, setRegTime] = useState<RegistrationTimeFilter>('all');
  const [regSort, setRegSort] = useState<RegistrationSortOption>('-applied_at');
  const [regPage, setRegPage] = useState(1);
  const [regs, setRegs] = useState<ListResponse<RegistrationView> | null>(null);
  const [regsLoading, setRegsLoading] = useState(true);
  const [regsError, setRegsError] = useState<string | null>(null);
  const [regSuccess, setRegSuccess] = useState<string | null>(null);
  const [cancelTarget, setCancelTarget] = useState<RegistrationView | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const regsReqIdRef = useRef(0);

  // Speaker submissions filters & state
  const subEventId = searchParams.get('event_id') || undefined;
  const [subStatus, setSubStatus] = useState<string>('all');
  const [subTime, setSubTime] = useState<SubmissionTimeFilter>('all');
  const [subSort, setSubSort] = useState<SubmissionSortOption>('-submitted_at');
  const [subPage, setSubPage] = useState(1);
  const [subs, setSubs] = useState<ListResponse<SpeakerSubmissionView> | null>(null);
  const [subsLoading, setSubsLoading] = useState(true);
  const [subsError, setSubsError] = useState<string | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const subsReqIdRef = useRef(0);

  // Per-row .ics download state
  const downloadingIcsRowRef = useRef<Set<string>>(new Set());
  const [downloadingIcsRowIds, setDownloadingIcsRowIds] = useState<Set<string>>(() => new Set());
  const icsAbortsRef = useRef<Map<string, AbortController>>(new Map());

  useEffect(() => {
    const aborts = icsAbortsRef.current;
    return () => {
      for (const ctrl of aborts.values()) {
        ctrl.abort();
      }
      aborts.clear();
    };
  }, []);

  const handleDownloadRowIcs = async (
    rowId: string,
    eventId: string,
    tab: 'registrations' | 'submissions',
  ) => {
    if (downloadingIcsRowRef.current.has(rowId)) return;
    downloadingIcsRowRef.current.add(rowId);
    setDownloadingIcsRowIds((prev) => {
      const next = new Set(prev);
      next.add(rowId);
      return next;
    });
    if (tab === 'registrations') setRegsError(null);
    else setSubsError(null);

    const controller = new AbortController();
    icsAbortsRef.current.set(rowId, controller);
    try {
      await downloadEventIcs(eventId, controller.signal);
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') return;
      const msg = getFriendlyErrorMessage(err);
      if (tab === 'registrations') setRegsError(msg);
      else setSubsError(msg);
    } finally {
      downloadingIcsRowRef.current.delete(rowId);
      icsAbortsRef.current.delete(rowId);
      setDownloadingIcsRowIds((prev) => {
        const next = new Set(prev);
        next.delete(rowId);
        return next;
      });
    }
  };

  const loadRegistrations = useCallback(async () => {
    const reqId = ++regsReqIdRef.current;
    await Promise.resolve();
    if (reqId !== regsReqIdRef.current) return;
    setRegsLoading(true);
    setRegsError(null);
    try {
      const res = await apiFetch<ListResponse<RegistrationView>>('/api/v1/me/registrations', {
        query: {
          status: regStatus === 'all' ? undefined : regStatus,
          time: activeTab === 'history' ? 'past' : regTime,
          sort: regSort,
          page: activeTab === 'history' ? 1 : regPage,
          page_size: activeTab === 'history' ? 100 : 20,
        },
      });
      if (reqId !== regsReqIdRef.current) return;
      setRegs(res);
      setNowMs(Date.now());
    } catch (err) {
      if (reqId !== regsReqIdRef.current) return;
      setRegsError(getFriendlyErrorMessage(err));
    } finally {
      if (reqId === regsReqIdRef.current) {
        setRegsLoading(false);
      }
    }
  }, [activeTab, regStatus, regTime, regSort, regPage]);

  const loadSubmissions = useCallback(async () => {
    const reqId = ++subsReqIdRef.current;
    await Promise.resolve();
    if (reqId !== subsReqIdRef.current) return;
    setSubsLoading(true);
    setSubsError(null);
    try {
      const res = await apiFetch<ListResponse<SpeakerSubmissionView>>(
        '/api/v1/me/speaker-submissions',
        {
          query: {
            status: subStatus === 'all' ? undefined : subStatus,
            time: subTime,
            event_id: subEventId,
            sort: subSort,
            page: subPage,
            page_size: 20,
          },
        },
      );
      if (reqId !== subsReqIdRef.current) return;
      setSubs(res);
      setNowMs(Date.now());
    } catch (err) {
      if (reqId !== subsReqIdRef.current) return;
      setSubsError(getFriendlyErrorMessage(err));
    } finally {
      if (reqId === subsReqIdRef.current) {
        setSubsLoading(false);
      }
    }
  }, [subStatus, subTime, subEventId, subSort, subPage]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadRegistrations();
    });
    return () => {
      active = false;
    };
  }, [loadRegistrations]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadSubmissions();
    });
    return () => {
      active = false;
    };
  }, [loadSubmissions]);

  const hasRegFilter = regStatus !== 'all' || regTime !== 'all';
  const hasSubFilter = subStatus !== 'all' || subTime !== 'all' || Boolean(subEventId);

  const handleConfirmCancelRegistration = async () => {
    if (!cancelTarget) return;
    setCancelling(true);
    setRegsError(null);
    setRegSuccess(null);
    try {
      const res = await apiFetch<RegistrationView>(
        `/api/v1/me/registrations/${encodeURIComponent(cancelTarget.id)}/cancel`,
        {
          method: 'POST',
        },
      );
      const wasWaitlisted = cancelTarget.status === 'waitlisted';
      setCancelTarget(null);
      setRegSuccess(
        wasWaitlisted
          ? 'Đã rời danh sách chờ.'
          : res.registered_at
            ? 'Đã hủy đăng ký tham dự sự kiện.'
            : 'Đã rút đơn đăng ký tham dự.',
      );
      await loadRegistrations();
    } catch (err) {
      setCancelTarget(null);
      setRegsError(getFriendlyErrorMessage(err));
      await loadRegistrations();
    } finally {
      setCancelling(false);
    }
  };

  const tabHref = (tab: 'registrations' | 'submissions' | 'history') => {
    const next = new URLSearchParams(searchParams);
    next.set('tab', tab);
    return `/me/participations?${next.toString()}`;
  };
  const pageTitle =
    activeTab === 'history'
      ? 'Lịch sử tham gia'
      : activeTab === 'submissions'
        ? 'Bài nộp diễn giả'
        : 'Đăng ký tham dự';

  return (
    <AccountFrame>
      <div className="ui-flex-col ui-gap-6">
      <header className="grid ui-gap-4 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-start">
        <div>
          <h1 className="m-0 text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">{pageTitle}</h1>
          <p className="ui-m-0 ui-mt-2 text-base text-text-muted">
            Theo dõi đơn đăng ký, bài nộp diễn giả và lịch sử tham gia.
          </p>
        </div>
        <Button asChild className="min-h-ext-48">
          <Link to="/events">Khám phá sự kiện mới</Link>
        </Button>
      </header>

      <nav className="grid grid-cols-3 ui-gap-1 rounded-md bg-surface-muted p-1" aria-label="Nội dung tham gia">
        <Link
          to={tabHref('registrations')}
          aria-current={activeTab === 'registrations' ? 'page' : undefined}
          className={cn(
            'ui-flex min-h-ext-48 min-w-0 ui-items-center [justify-content:center] ui-gap-1 rounded-lg px-2 text-sm font-medium no-underline outline-none focus-visible:shadow-focus',
            activeTab === 'registrations'
              ? 'border border-solid border-border-hairline bg-surface-base text-text-strong shadow-card'
              : 'text-text-muted hover:bg-surface-base hover:text-text-strong',
          )}
        >
          <Ticket className="size-ext-16 shrink-0" aria-hidden="true" />
          <span>Đăng ký<span className="hidden sm:inline"> ({regs?.meta.total_items ?? 0})</span></span>
        </Link>
        <Link
          to={tabHref('submissions')}
          aria-current={activeTab === 'submissions' ? 'page' : undefined}
          className={cn(
            'ui-flex min-h-ext-48 min-w-0 ui-items-center [justify-content:center] ui-gap-1 rounded-lg px-2 text-sm font-medium no-underline outline-none focus-visible:shadow-focus',
            activeTab === 'submissions'
              ? 'border border-solid border-border-hairline bg-surface-base text-text-strong shadow-card'
              : 'text-text-muted hover:bg-surface-base hover:text-text-strong',
          )}
        >
          <Mic className="size-ext-16 shrink-0" aria-hidden="true" />
          <span>Bài nộp<span className="hidden sm:inline"> ({subs?.meta.total_items ?? 0})</span></span>
        </Link>
        <Link
          to={tabHref('history')}
          aria-current={activeTab === 'history' ? 'page' : undefined}
          className={cn(
            'ui-flex min-h-ext-48 min-w-0 ui-items-center [justify-content:center] ui-gap-1 rounded-lg px-2 text-sm font-medium no-underline outline-none focus-visible:shadow-focus',
            activeTab === 'history'
              ? 'border border-solid border-border-hairline bg-surface-base text-text-strong shadow-card'
              : 'text-text-muted hover:bg-surface-base hover:text-text-strong',
          )}
        >
          <History className="size-ext-16 shrink-0" aria-hidden="true" />
          <span>Lịch sử</span>
        </Link>
      </nav>

      {activeTab === 'registrations' ? (
        <RegistrationsTab
          regs={regs}
          regsLoading={regsLoading}
          regsError={regsError}
          regSuccess={regSuccess}
          regStatus={regStatus}
          regTime={regTime}
          regSort={regSort}
          hasRegFilter={hasRegFilter}
          nowMs={nowMs}
          downloadingIcsRowIds={downloadingIcsRowIds}
          onStatusChange={(next) => {
            setRegStatus(next);
            setRegPage(1);
          }}
          onTimeChange={(next) => {
            setRegTime(next);
            setRegPage(1);
          }}
          onSortChange={(next) => {
            setRegSort(next);
            setRegPage(1);
          }}
          onResetFilters={() => {
            setRegStatus('all');
            setRegTime('all');
            setRegSort('-applied_at');
            setRegPage(1);
          }}
          onPageChange={setRegPage}
          onRequestCancel={setCancelTarget}
          onDownloadRowIcs={(rowId, eventId) =>
            void handleDownloadRowIcs(rowId, eventId, 'registrations')
          }
        />
      ) : activeTab === 'submissions' ? (
        <SubmissionsTab
          subs={subs}
          subsLoading={subsLoading}
          subsError={subsError}
          subStatus={subStatus}
          subTime={subTime}
          subSort={subSort}
          hasSubFilter={hasSubFilter}
          downloadingIcsRowIds={downloadingIcsRowIds}
          onStatusChange={(next) => {
            setSubStatus(next);
            setSubPage(1);
          }}
          onTimeChange={(next) => {
            setSubTime(next);
            setSubPage(1);
          }}
          onSortChange={(next) => {
            setSubSort(next);
            setSubPage(1);
          }}
          onResetFilters={() => {
            setSubStatus('all');
            setSubTime('all');
            setSubSort('-submitted_at');
            setSubPage(1);
            if (subEventId) {
              const next = new URLSearchParams(searchParams);
              next.delete('event_id');
              setSearchParams(next, { replace: true });
            }
          }}
          onPageChange={setSubPage}
          onDownloadRowIcs={(rowId, eventId) =>
            void handleDownloadRowIcs(rowId, eventId, 'submissions')
          }
        />
      ) : (
        <ParticipationHistory registrations={regs?.data ?? []} />
      )}

      <CancelRegistrationModal
        target={cancelTarget}
        cancelling={cancelling}
        onClose={() => setCancelTarget(null)}
        onConfirm={() => void handleConfirmCancelRegistration()}
      />
      </div>
    </AccountFrame>
  );
}

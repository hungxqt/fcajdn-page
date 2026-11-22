import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Mic, Ticket } from 'lucide-react';
import { useI18n } from '../../i18n/I18nContext';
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
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { ListResponse, RegistrationView, SpeakerSubmissionView } from '../../types/api';

export function MyParticipationsPage({
  defaultTab = 'registrations',
}: {
  defaultTab?: 'registrations' | 'submissions';
}) {
  const { t } = useI18n();
  const [searchParams, setSearchParams] = useSearchParams();
  const activeTab =
    (searchParams.get('tab') as 'registrations' | 'submissions' | null) || defaultTab;

  useDocumentTitle(
    activeTab === 'submissions' ? t('routes.mySubmissionsTab') : t('routes.myParticipations'),
  );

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
          time: regTime,
          sort: regSort,
          page: regPage,
          page_size: 20,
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
  }, [regStatus, regTime, regSort, regPage]);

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
          ? t('me.participations.leftWaitlistMsg')
          : res.registered_at
            ? t('me.participations.cancelledRegMsg')
            : t('me.participations.withdrawnRegMsg'),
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

  const switchTab = (tab: 'registrations' | 'submissions') => {
    const next = new URLSearchParams(searchParams);
    next.set('tab', tab);
    setSearchParams(next, { replace: true });
  };

  return (
    <div className="flex flex-col gap-6">
      <div className="page-header mb-0">
        <div>
          <h1 className="page-title">{t('me.participations.pageTitle')}</h1>
          <p className="page-subtitle">
            {t('me.participations.pageSubtitle')}
          </p>
        </div>
        <Link to="/events" className="btn btn-primary">
          {t('me.participations.exploreBtn')}
        </Link>
      </div>

      <div className="tabs" role="tablist" aria-label={t('me.participations.tablistAria')}>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'registrations'}
          className={`tab-btn ${activeTab === 'registrations' ? 'active' : ''}`}
          onClick={() => switchTab('registrations')}
        >
          <span className="flex items-center gap-2">
            <Ticket size={14} />
            {t('me.participations.tabRegistrations', { count: regs?.meta.total_items ?? 0 })}
          </span>
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'submissions'}
          className={`tab-btn ${activeTab === 'submissions' ? 'active' : ''}`}
          onClick={() => switchTab('submissions')}
        >
          <span className="flex items-center gap-2">
            <Mic size={14} />
            {t('me.participations.tabSubmissions', { count: subs?.meta.total_items ?? 0 })}
          </span>
        </button>
      </div>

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
      ) : (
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
      )}

      <CancelRegistrationModal
        target={cancelTarget}
        cancelling={cancelling}
        onClose={() => setCancelTarget(null)}
        onConfirm={() => void handleConfirmCancelRegistration()}
      />
    </div>
  );
}

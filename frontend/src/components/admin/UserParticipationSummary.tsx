import { useCallback, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { AlertTriangle, CheckCircle2 } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import { useI18n } from '../../i18n/I18nContext';
import { ApiError, apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  eventStatusLabel,
  formatCheckInMethodLabel,
  formatDateRange,
  formatEventDateTime,
} from '../../lib/format';
import type {
  AdminUserDetailView,
  UserAttendanceListResponse,
  UserAttendanceOutcomeFilter,
} from '../../types/api';

export function UserParticipationSummary({
  detail,
}: {
  detail: AdminUserDetailView;
}) {
  const { t } = useI18n();
  return (
    <Card>
      <h2 className="section-title">{t('admin.users.participationSummary.summaryTitle')}</h2>
      <div className="grid-3">
        <div className="stat-card stat-card-compact">
          <div className="stat-label">{t('admin.users.participationSummary.regLabel')}</div>
          <div className="stat-value">{detail.registration_count}</div>
        </div>
        <div className="stat-card stat-card-compact">
          <div className="stat-label">{t('admin.users.participationSummary.pendingLabel')}</div>
          <div className="stat-value">{detail.pending_application_count ?? 0}</div>
        </div>
        <div className="stat-card stat-card-compact">
          <div className="stat-label">{t('admin.users.participationSummary.speakerLabel')}</div>
          <div className="stat-value">{detail.speaker_submission_count ?? 0}</div>
        </div>
      </div>
    </Card>
  );
}

export function UserAttendanceHistoryCard({
  userId,
  detail,
}: {
  userId: string;
  detail: AdminUserDetailView;
}) {
  const { t } = useI18n();
  const [attendanceOutcome, setAttendanceOutcome] =
    useState<UserAttendanceOutcomeFilter>('all');
  const [attendancePage, setAttendancePage] = useState(1);
  const [attendanceList, setAttendanceList] = useState<UserAttendanceListResponse | null>(null);
  const [attendanceLoading, setAttendanceLoading] = useState(false);
  const [attendanceError, setAttendanceError] = useState<string | null>(null);
  const attendanceReqSeqRef = useRef(0);

  const loadAttendance = useCallback(
    async (signal?: AbortSignal) => {
      if (!userId) return;
      const reqId = ++attendanceReqSeqRef.current;
      setAttendanceLoading(true);
      setAttendanceError(null);
      try {
        const res = await apiFetch<UserAttendanceListResponse>(
          `/api/v1/admin/users/${encodeURIComponent(userId)}/attendance`,
          {
            query: {
              outcome: attendanceOutcome,
              page: attendancePage,
              page_size: 20,
            },
            signal,
          },
        );
        if (signal?.aborted || reqId !== attendanceReqSeqRef.current) return;
        setAttendanceList(res);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (signal?.aborted || reqId !== attendanceReqSeqRef.current) return;
        if (err instanceof ApiError && err.status === 404) {
          setAttendanceList({
            data: [],
            meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 },
          });
          return;
        }
        setAttendanceError(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted && reqId === attendanceReqSeqRef.current) {
          setAttendanceLoading(false);
        }
      }
    },
    [userId, attendanceOutcome, attendancePage],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadAttendance(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadAttendance]);

  return (
    <Card>
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="section-title mb-1">
            {t('admin.users.participationSummary.attendanceTitle')}
          </h2>
          <p className="text-xs text-subtle m-0">
            {t('admin.users.participationSummary.attendanceHint')}
          </p>
        </div>
        {detail.attendance_summary?.last_checked_in_at ? (
          <span className="text-xs text-muted tabular-nums">
            {t('admin.users.participationSummary.lastCheckIn')}{' '}
            {formatEventDateTime(detail.attendance_summary.last_checked_in_at)}
          </span>
        ) : null}
      </div>

      <div className="grid-3 mt-4">
        <div className="stat-card stat-card-compact">
          <div className="stat-label">
            {t('admin.users.participationSummary.checkedInAttendee')}
          </div>
          <div className="stat-value">
            {detail.attendance_summary?.checked_in_attendee_count ?? 0}
          </div>
        </div>
        <div className="stat-card stat-card-compact">
          <div className="stat-label">
            {t('admin.users.participationSummary.checkedInSpeaker')}
          </div>
          <div className="stat-value">
            {detail.attendance_summary?.checked_in_speaker_count ?? 0}
          </div>
        </div>
        <div className="stat-card stat-card-compact">
          <div className="stat-label">{t('admin.users.participationSummary.noShowLabel')}</div>
          <div className="stat-value">
            {detail.attendance_summary?.no_show_count ?? 0} /{' '}
            {detail.attendance_summary?.tracked_completed_registered_count ?? 0}
          </div>
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-3 mt-5 mb-3">
        <select
          aria-label={t('admin.users.participationSummary.filterOutcomeAria')}
          className="select select-inline"
          value={attendanceOutcome}
          onChange={(e) => {
            setAttendanceOutcome(e.target.value as UserAttendanceOutcomeFilter);
            setAttendancePage(1);
          }}
        >
          <option value="all">{t('common.all')}</option>
          <option value="checked_in">{t('admin.users.participationSummary.outcomeCheckedIn')}</option>
          <option value="no_show">{t('admin.users.participationSummary.outcomeNoShow')}</option>
        </select>

        {attendanceList ? (
          <span className="text-xs text-muted tabular-nums">
            {t('admin.users.participationSummary.recordCount', {
              count: attendanceList.meta.total_items,
            })}
          </span>
        ) : null}
      </div>

      {attendanceError ? (
        <Alert
          tone="destructive"
          action={
            <Button size="sm" variant="secondary" onClick={() => void loadAttendance()}>
              {t('common.retry')}
            </Button>
          }
        >
          {attendanceError}
        </Alert>
      ) : attendanceLoading && !attendanceList ? (
        <LoadingState label={t('admin.users.participationSummary.loadingAttendance')} />
      ) : !attendanceList || attendanceList.data.length === 0 ? (
        <EmptyState
          title={t('admin.users.participationSummary.emptyTitleAttendance')}
          description={t('admin.users.participationSummary.emptyDescAttendance')}
        />
      ) : (
        <div className="flex flex-col gap-4">
          <div className="table-wrap" tabIndex={0} role="region" aria-label={t('tables.regions.userAttendance')}>
            <table className="table table-responsive-cards">
              <thead>
                <tr>
                  <th scope="col">{t('tables.cols.event')}</th>
                  <th scope="col">{t('tables.cols.role')}</th>
                  <th scope="col">{t('tables.cols.outcome')}</th>
                  <th scope="col">{t('tables.cols.checkInTime')}</th>
                </tr>
              </thead>
              <tbody>
                {attendanceList.data.map((row) => {
                  const methodLabel = formatCheckInMethodLabel(row.check_in_method);
                  return (
                    <tr key={row.participation_id}>
                      <td data-label={t('tables.cols.event')}>
                        <Link
                          to={`/admin/events/${row.event.id}`}
                          className="font-medium link-underline"
                        >
                          {row.event.title}
                        </Link>
                        <div className="text-xs text-muted tabular-nums mt-1">
                          {formatDateRange(row.event.starts_at, row.event.ends_at)} ·{' '}
                          {eventStatusLabel(row.event.status)}
                        </div>
                      </td>
                      <td data-label={t('tables.cols.role')}>
                        {row.participation_type === 'speaker'
                          ? t('admin.users.participationSummary.roleSpeaker')
                          : t('admin.users.participationSummary.roleAttendee')}
                      </td>
                      <td data-label={t('tables.cols.outcome')}>
                        {row.outcome === 'checked_in' ? (
                          <Badge tone="ink">
                            <CheckCircle2 size={12} aria-hidden="true" />
                            <span>{t('admin.users.participationSummary.outcomeCheckedIn')}</span>
                          </Badge>
                        ) : (
                          <Badge tone="outline" className="badge-warning">
                            <AlertTriangle size={12} aria-hidden="true" />
                            <span>{t('admin.users.participationSummary.outcomeNoShow')}</span>
                          </Badge>
                        )}
                      </td>
                      <td data-label={t('tables.cols.checkInTime')} className="text-xs text-muted tabular-nums">
                        {row.checked_in_at
                          ? `${formatEventDateTime(row.checked_in_at)}${
                              methodLabel ? ` · ${methodLabel}` : ''
                            }`
                          : t('common.emptyDash')}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          <Pagination meta={attendanceList.meta} onPageChange={setAttendancePage} />
        </div>
      )}
    </Card>
  );
}

import { Link } from 'react-router-dom';
import { Calendar, MapPin } from 'lucide-react';
import { Badge } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import { useI18n } from '../../i18n/I18nContext';
import {
  computeEffectiveSubmissionStatus,
  fallbackStatusLabel,
  formatDateRange,
  formatEventDateTime,
  submissionStatusBadgeTone,
  submissionStatusLabel,
} from '../../lib/format';
import type {
  AdminSpeakerSubmissionSummaryView,
  EventView,
  ListResponse,
} from '../../types/api';

export function AdminEventSubmissionsTab({
  event,
  submissions,
  subsLoading,
  onPageChange,
}: {
  event: EventView;
  submissions: ListResponse<AdminSpeakerSubmissionSummaryView> | null;
  subsLoading: boolean;
  onPageChange: (page: number) => void;
}) {
  const { t } = useI18n();
  return (
    <div className="flex flex-col gap-4">
      {subsLoading && !submissions ? (
        <LoadingState label={t('admin.events.submissionsTab.loading')} />
      ) : !submissions || submissions.data.length === 0 ? (
        <EmptyState title={t('admin.events.submissionsTab.emptyTitle')} />
      ) : (
        <>
          <div className="table-wrap" tabIndex={0} role="region" aria-label={t('tables.regions.eventSubmissions')}>
            <table className="table table-responsive-cards">
              <thead>
                <tr>
                  <th scope="col">{t('tables.cols.topic')}</th>
                  <th scope="col">{t('tables.cols.applicant')}</th>
                  <th scope="col">{t('tables.cols.status')}</th>
                  <th scope="col">{t('tables.cols.slides')}</th>
                  <th scope="col">{t('tables.cols.actions')}</th>
                </tr>
              </thead>
              <tbody>
                {submissions.data.map((sub) => {
                  const effectiveStatus = computeEffectiveSubmissionStatus(
                    sub.status,
                    sub.event?.status ?? event.status,
                    sub.effective_status,
                  );
                  const resolvedEventStatus = sub.event?.status ?? event.status;
                  const canReviewSub =
                    sub.status === 'pending' && resolvedEventStatus === 'published';
                  const canScheduleSub =
                    sub.status === 'approved' && resolvedEventStatus === 'published';

                  return (
                    <tr key={sub.id}>
                      <td data-label={t('tables.cols.topic')}>
                        <div className="font-medium">{sub.topic_title}</div>
                        {sub.status === 'approved' ? (
                          <div className="flex items-center gap-1 flex-wrap mt-1">
                            {sub.session_starts_at ? (
                              <Badge tone="neutral" className="tabular-nums">
                                <Calendar size={11} aria-hidden="true" />
                                {sub.session_ends_at
                                  ? formatDateRange(sub.session_starts_at, sub.session_ends_at)
                                  : formatEventDateTime(sub.session_starts_at)}
                              </Badge>
                            ) : (
                              <Badge tone="outline">
                                {t('admin.events.submissionsTab.unscheduled')}
                              </Badge>
                            )}
                            {sub.session_room ? (
                              <Badge tone="outline">
                                <MapPin size={11} aria-hidden="true" />
                                {sub.session_room}
                              </Badge>
                            ) : null}
                          </div>
                        ) : null}
                      </td>
                      <td data-label={t('tables.cols.applicant')}>
                        <div>{sub.applicant.name}</div>
                        <div className="text-xs text-subtle">{sub.applicant.email}</div>
                      </td>
                      <td data-label={t('tables.cols.status')}>
                        <div className="flex items-center gap-1 flex-wrap">
                          <Badge tone={submissionStatusBadgeTone(effectiveStatus)}>
                            {submissionStatusLabel(effectiveStatus)}
                          </Badge>
                          {sub.attendee_fallback &&
                          (sub.attendee_fallback.requested ||
                            sub.attendee_fallback.intent_status !== null) ? (
                            <Badge tone="outline">
                              {fallbackStatusLabel(
                                sub.attendee_fallback.effective_status ??
                                  sub.attendee_fallback.intent_status,
                              )}
                            </Badge>
                          ) : null}
                        </div>
                      </td>
                      <td data-label={t('tables.cols.slides')}>
                        <div className="flex items-center gap-1 flex-wrap">
                          <span>
                            {sub.has_file
                              ? t('admin.events.submissionsTab.hasSlides')
                              : t('admin.events.submissionsTab.noSlides')}
                          </span>
                          {sub.slides_shared_publicly ? (
                            <Badge tone="ink">
                              {t('admin.events.submissionsTab.sharedPublicly')}
                            </Badge>
                          ) : null}
                        </div>
                      </td>
                      <td data-label={t('tables.cols.actions')}>
                        <div className="flex items-center gap-2 flex-wrap">
                          {canScheduleSub ? (
                            <Link
                              to={`/admin/submissions/${sub.id}#schedule`}
                              className="btn btn-outline btn-sm"
                            >
                              {t('admin.events.submissionsTab.scheduleBtn')}
                            </Link>
                          ) : null}
                          <Link
                            to={`/admin/submissions/${sub.id}`}
                            className={
                              canReviewSub
                                ? 'btn btn-primary btn-sm'
                                : 'btn btn-secondary btn-sm'
                            }
                          >
                            {canReviewSub
                              ? t('admin.events.submissionsTab.viewDetail')
                              : t('admin.events.submissionsTab.detailBtn')}
                          </Link>
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          <Pagination meta={submissions.meta} onPageChange={onPageChange} />
        </>
      )}
    </div>
  );
}

import { Link } from 'react-router-dom';
import { Calendar, FileText, Ticket } from 'lucide-react';
import { useI18n } from '../../i18n/I18nContext';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import {
  computeEffectiveSubmissionStatus,
  fallbackStatusLabel,
  formatEventDateTime,
  speakerApplicationStatusLabel,
  submissionStatusBadgeTone,
} from '../../lib/format';
import type { ListResponse, SpeakerSubmissionView } from '../../types/api';

export type SubmissionTimeFilter = 'all' | 'upcoming' | 'past';

export type SubmissionSortOption =
  | '-submitted_at'
  | 'submitted_at'
  | 'event_starts_at'
  | '-event_starts_at';

export function SubmissionsTab({
  subs,
  subsLoading,
  subsError,
  subStatus,
  subTime,
  subSort,
  hasSubFilter,
  downloadingIcsRowIds,
  onStatusChange,
  onTimeChange,
  onSortChange,
  onResetFilters,
  onPageChange,
  onDownloadRowIcs,
}: {
  subs: ListResponse<SpeakerSubmissionView> | null;
  subsLoading: boolean;
  subsError: string | null;
  subStatus: string;
  subTime: SubmissionTimeFilter;
  subSort: SubmissionSortOption;
  hasSubFilter: boolean;
  downloadingIcsRowIds: Set<string>;
  onStatusChange: (status: string) => void;
  onTimeChange: (time: SubmissionTimeFilter) => void;
  onSortChange: (sort: SubmissionSortOption) => void;
  onResetFilters: () => void;
  onPageChange: (page: number) => void;
  onDownloadRowIcs: (rowId: string, eventId: string) => void;
}) {
  const { t } = useI18n();

  return (
    <div className="flex flex-col gap-4">
      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <select
            aria-label={t('me.participations.filterSubStatusAria')}
            className="select select-inline"
            value={subStatus}
            onChange={(e) => onStatusChange(e.target.value)}
          >
            <option value="all">{t('me.participations.statusAll')}</option>
            <option value="pending">{t('me.participations.statusPending')}</option>
            <option value="revision_requested">{t('me.participations.subStatusRevision')}</option>
            <option value="approved">{t('me.participations.subStatusApproved')}</option>
            <option value="rejected">{t('me.participations.statusRejected')}</option>
            <option value="withdrawn">{t('me.participations.subStatusWithdrawn')}</option>
            <option value="revoked">{t('me.participations.subStatusRevoked')}</option>
          </select>

          <select
            aria-label={t('me.participations.filterTimeAria')}
            className="select select-inline"
            value={subTime}
            onChange={(e) => onTimeChange(e.target.value as SubmissionTimeFilter)}
          >
            <option value="all">{t('me.participations.timeAll')}</option>
            <option value="upcoming">{t('me.participations.subTimeUpcoming')}</option>
            <option value="past">{t('me.participations.subTimePast')}</option>
          </select>

          <select
            aria-label={t('me.participations.sortSubAria')}
            className="select select-inline"
            value={subSort}
            onChange={(e) => onSortChange(e.target.value as SubmissionSortOption)}
          >
            <option value="-submitted_at">{t('me.participations.sortNewestApplied')}</option>
            <option value="submitted_at">{t('me.participations.sortOldestApplied')}</option>
            <option value="event_starts_at">{t('me.participations.sortEventSoonest')}</option>
            <option value="-event_starts_at">{t('me.participations.sortEventFarthest')}</option>
          </select>
        </div>
      </Card>

      {subsError ? <Alert tone="destructive">{subsError}</Alert> : null}

      {subsLoading && !subs ? (
        <LoadingState label={t('me.participations.loadingSubs')} />
      ) : !subs || subs.data.length === 0 ? (
        hasSubFilter ? (
          <EmptyState
            title={t('me.participations.emptyFilteredSubsTitle')}
            description={t('me.participations.emptyFilteredSubsDesc')}
            action={
              <Button variant="outline" onClick={onResetFilters}>
                {t('common.resetFilters')}
              </Button>
            }
          />
        ) : (
          <EmptyState
            title={t('me.participations.emptySubsTitle')}
            description={t('me.participations.emptySubsDesc')}
            action={
              <Link to="/events" className="btn btn-primary">
                {t('me.participations.findSpeakerEventsBtn')}
              </Link>
            }
          />
        )
      ) : (
        <>
          <div className="flex flex-col gap-3">
            {subs.data.map((sub) => {
              const effective = computeEffectiveSubmissionStatus(
                sub.status,
                sub.event.status,
                sub.effective_status,
              );
              const canViewSpeakerTicket =
                Boolean(sub.participation_id) &&
                (sub.status === 'approved' ||
                  sub.status === 'revoked' ||
                  (sub.status === 'withdrawn' && Boolean(sub.reviewed_at)));
              const canExportSpeakerIcs =
                sub.status === 'approved' &&
                (sub.event.status === 'published' ||
                  sub.event.status === 'completed' ||
                  sub.event.status === 'cancelled');

              return (
                <Card key={sub.id} compact>
                  <div className="flex items-start justify-between gap-4 flex-wrap">
                    <div className="participation-item-main">
                      <div className="flex items-center gap-2 flex-wrap">
                        <Badge tone={submissionStatusBadgeTone(effective)}>
                          {speakerApplicationStatusLabel(effective)}
                        </Badge>
                        {sub.attendee_fallback?.intent_status ? (
                          <Badge tone="outline">
                            {fallbackStatusLabel(
                              sub.attendee_fallback.effective_status ??
                                sub.attendee_fallback.intent_status,
                              sub.attendee_fallback.activated_participation_status,
                            )}
                          </Badge>
                        ) : null}
                        {sub.file ? (
                          <Badge tone="outline">
                            <FileText size={12} aria-hidden="true" />
                            {sub.file.original_filename}
                          </Badge>
                        ) : null}
                        <span className="text-xs text-subtle tabular-nums">
                          {t('me.participations.subSubmittedAt', {
                            time: formatEventDateTime(sub.submitted_at),
                          })}
                        </span>
                      </div>

                      <Link
                        to={`/me/submissions/${sub.id}`}
                        className="participation-item-title"
                      >
                        {sub.topic_title}
                      </Link>

                      <div className="text-sm text-muted mt-1">
                        {t('me.participations.subEventPrefix')} <strong>{sub.event.title}</strong> ·{' '}
                        <span className="tabular-nums">
                          {formatEventDateTime(sub.event.starts_at)}
                        </span>
                      </div>

                      {(sub.status === 'pending' || sub.status === 'revision_requested') &&
                      effective === 'event_completed' ? (
                        <div className="mt-2 text-xs text-subtle">
                          {t('me.participations.subNoteCompletedPending')}
                        </div>
                      ) : (sub.status === 'pending' || sub.status === 'revision_requested') &&
                        effective === 'event_cancelled' ? (
                        <div className="mt-2 text-xs text-subtle">
                          {t('me.participations.subNoteCancelledPending')}
                        </div>
                      ) : effective === 'revision_requested' ? (
                        <div className="mt-2 text-xs text-subtle">
                          {t('me.participations.subNoteRevisionRequested')}
                        </div>
                      ) : sub.status === 'revoked' ? (
                        <div className="mt-2 text-xs text-destructive">
                          {t('me.participations.subNoteRevoked')}
                        </div>
                      ) : null}

                      {sub.review_note ? (
                        <div
                          className={`mt-2 text-xs ${
                            sub.status === 'rejected' || sub.status === 'revoked'
                              ? 'note-box-destructive'
                              : 'note-box'
                          }`}
                        >
                          <strong>{t('me.participations.reviewNotePrefix')}</strong> {sub.review_note}
                        </div>
                      ) : null}
                    </div>

                    <div className="flex items-center gap-2 flex-wrap">
                      {canViewSpeakerTicket ? (
                        <Link
                          to={`/me/participations/${encodeURIComponent(sub.participation_id)}/ticket`}
                          className="btn btn-outline btn-sm"
                        >
                          <Ticket size={14} aria-hidden="true" />
                          {t('me.participations.viewTicketBtn')}
                        </Link>
                      ) : null}
                      {canExportSpeakerIcs ? (
                        <Button
                          variant="outline"
                          size="sm"
                          loading={downloadingIcsRowIds.has(sub.id)}
                          onClick={() => onDownloadRowIcs(sub.id, sub.event.id)}
                        >
                          <Calendar size={14} aria-hidden="true" />
                          {t('me.participations.downloadIcsBtn')}
                        </Button>
                      ) : null}
                      <Link
                        to={`/me/submissions/${sub.id}`}
                        className="btn btn-primary btn-sm"
                      >
                        {t('me.participations.subDetailSlidesBtn')}
                      </Link>
                    </div>
                  </div>
                </Card>
              );
            })}
          </div>
          <Pagination meta={subs.meta} onPageChange={onPageChange} />
        </>
      )}
    </div>
  );
}

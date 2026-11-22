import { Link } from 'react-router-dom';
import { Calendar, MessageSquare, Ticket } from 'lucide-react';
import { useI18n } from '../../i18n/I18nContext';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import {
  computeEffectiveRegistrationStatus,
  formatDateRange,
  formatEventDateTime,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from '../../lib/format';
import type {
  ListResponse,
  MyRegistrationApplicationView,
  RegistrationView,
} from '../../types/api';

export type RegistrationFilterStatus =
  | 'all'
  | 'waitlisted'
  | 'pending'
  | 'registered'
  | 'rejected'
  | 'cancelled';

export type RegistrationTimeFilter = 'upcoming' | 'past' | 'all';

export type RegistrationSortOption =
  | '-applied_at'
  | 'applied_at'
  | 'event_starts_at'
  | '-event_starts_at';

export function RegistrationsTab({
  regs,
  regsLoading,
  regsError,
  regSuccess,
  regStatus,
  regTime,
  regSort,
  hasRegFilter,
  nowMs,
  downloadingIcsRowIds,
  onStatusChange,
  onTimeChange,
  onSortChange,
  onResetFilters,
  onPageChange,
  onRequestCancel,
  onDownloadRowIcs,
}: {
  regs: ListResponse<RegistrationView> | null;
  regsLoading: boolean;
  regsError: string | null;
  regSuccess: string | null;
  regStatus: RegistrationFilterStatus;
  regTime: RegistrationTimeFilter;
  regSort: RegistrationSortOption;
  hasRegFilter: boolean;
  nowMs: number;
  downloadingIcsRowIds: Set<string>;
  onStatusChange: (status: RegistrationFilterStatus) => void;
  onTimeChange: (time: RegistrationTimeFilter) => void;
  onSortChange: (sort: RegistrationSortOption) => void;
  onResetFilters: () => void;
  onPageChange: (page: number) => void;
  onRequestCancel: (reg: RegistrationView) => void;
  onDownloadRowIcs: (rowId: string, eventId: string) => void;
}) {
  const { t } = useI18n();

  return (
    <div className="flex flex-col gap-4">
      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <select
            aria-label={t('me.participations.filterRegStatusAria')}
            className="select select-inline"
            value={regStatus}
            onChange={(e) => onStatusChange(e.target.value as RegistrationFilterStatus)}
          >
            <option value="all">{t('me.participations.statusAll')}</option>
            <option value="waitlisted">{t('me.participations.statusWaitlisted')}</option>
            <option value="pending">{t('me.participations.statusPending')}</option>
            <option value="registered">{t('me.participations.statusApproved')}</option>
            <option value="rejected">{t('me.participations.statusRejected')}</option>
            <option value="cancelled">{t('me.participations.statusCancelled')}</option>
          </select>

          <select
            aria-label={t('me.participations.filterTimeAria')}
            className="select select-inline"
            value={regTime}
            onChange={(e) => onTimeChange(e.target.value as RegistrationTimeFilter)}
          >
            <option value="all">{t('me.participations.timeAll')}</option>
            <option value="upcoming">{t('me.participations.timeUpcoming')}</option>
            <option value="past">{t('me.participations.timePast')}</option>
          </select>

          <select
            aria-label={t('me.participations.sortRegAria')}
            className="select select-inline"
            value={regSort}
            onChange={(e) => onSortChange(e.target.value as RegistrationSortOption)}
          >
            <option value="-applied_at">{t('me.participations.sortNewestApplied')}</option>
            <option value="applied_at">{t('me.participations.sortOldestApplied')}</option>
            <option value="event_starts_at">{t('me.participations.sortEventSoonest')}</option>
            <option value="-event_starts_at">{t('me.participations.sortEventFarthest')}</option>
          </select>
        </div>
      </Card>

      {regsError ? <Alert tone="destructive">{regsError}</Alert> : null}
      {regSuccess ? <Alert tone="success">{regSuccess}</Alert> : null}

      {regsLoading && !regs ? (
        <LoadingState label={t('me.participations.loadingRegs')} />
      ) : !regs || regs.data.length === 0 ? (
        hasRegFilter ? (
          <EmptyState
            title={t('me.participations.emptyFilteredRegsTitle')}
            description={t('me.participations.emptyFilteredRegsDesc')}
            action={
              <Button variant="outline" onClick={onResetFilters}>
                {t('common.resetFilters')}
              </Button>
            }
          />
        ) : (
          <EmptyState
            title={t('me.participations.emptyRegsTitle')}
            description={t('me.participations.emptyRegsDesc')}
            action={
              <Link to="/events" className="btn btn-primary">
                {t('me.participations.browseEventsBtn')}
              </Link>
            }
          />
        )
      ) : (
        <>
          <div className="flex flex-col gap-3">
            {regs.data.map((reg) => {
              const effective = computeEffectiveRegistrationStatus(
                reg.status,
                reg.event.status,
                reg.event.starts_at,
                reg.effective_status,
                nowMs,
              );
              const canWithdrawPending =
                reg.status === 'pending' &&
                effective === 'pending' &&
                reg.event.status === 'published' &&
                (!reg.can_cancel_until ||
                  new Date(reg.can_cancel_until).getTime() > nowMs);
              const canLeaveWaitlist =
                reg.status === 'waitlisted' &&
                effective === 'waitlisted' &&
                reg.event.status === 'published' &&
                (!reg.can_cancel_until ||
                  new Date(reg.can_cancel_until).getTime() > nowMs);
              const fromFallback = reg.application?.source_type === 'speaker_fallback';
              const promoted = Boolean(reg.application?.promoted_at);
              const hasTargetedExtraPending = Boolean(
                (reg as RegistrationView & { has_targeted_extra_slot?: boolean })
                  .has_targeted_extra_slot ||
                  (
                    reg.application as
                      | (MyRegistrationApplicationView & { promotion_mode?: string | null })
                      | null
                  )?.promotion_mode === 'targeted_extra',
              );
              const canCancelConfirmed =
                reg.status === 'registered' &&
                effective === 'registered' &&
                reg.event.status === 'published' &&
                (!reg.can_cancel_until ||
                  new Date(reg.can_cancel_until).getTime() > nowMs);
              const eventStartsMs = new Date(reg.event.starts_at).getTime();
              const canReapply =
                (reg.status === 'rejected' || reg.status === 'cancelled') &&
                reg.event.status === 'published' &&
                (!Number.isFinite(eventStartsMs) || eventStartsMs > nowMs);
              const canViewTicket =
                reg.status === 'registered' ||
                (reg.status === 'cancelled' && Boolean(reg.registered_at));
              const canExportRowIcs =
                reg.status === 'registered' &&
                (reg.event.status === 'published' ||
                  reg.event.status === 'completed' ||
                  reg.event.status === 'cancelled');
              const eventEndsMs = new Date(reg.event.ends_at).getTime();
              const canGiveFeedback =
                reg.status === 'registered' &&
                (reg.event.status === 'published' || reg.event.status === 'completed') &&
                Number.isFinite(eventEndsMs) &&
                nowMs >= eventEndsMs &&
                nowMs < eventEndsMs + 30 * 24 * 60 * 60 * 1000;
              const appliedAt = reg.applied_at ?? reg.registered_at;

              return (
                <Card key={reg.id} compact>
                  <div className="flex items-start justify-between gap-4 flex-wrap">
                    <div className="participation-item-main">
                      <div className="flex items-center gap-2 flex-wrap">
                        <Badge tone={registrationStatusBadgeTone(effective)}>
                          {registrationStatusLabel(effective, reg.status)}
                          {effective === 'waitlisted' && reg.waitlist_position
                            ? t('me.participations.waitlistPositionSuffix', {
                                pos: reg.waitlist_position,
                              })
                            : ''}
                        </Badge>
                        {reg.status === 'registered' && effective !== 'registered' ? (
                          <Badge tone="ink">{t('me.participations.confirmedBadge')}</Badge>
                        ) : null}
                        {effective === 'pending' && hasTargetedExtraPending ? (
                          <Badge tone="outline">{t('me.participations.extraSlotPendingBadge')}</Badge>
                        ) : null}
                        {fromFallback ? (
                          <Badge tone="outline">{t('me.participations.fromFallbackBadge')}</Badge>
                        ) : null}
                        {appliedAt ? (
                          <span className="text-xs text-subtle tabular-nums">
                            {t('me.participations.appliedAtText', {
                              time: formatEventDateTime(appliedAt),
                            })}
                          </span>
                        ) : null}
                        {reg.registered_at && reg.application ? (
                          <span className="text-xs text-subtle tabular-nums">
                            {t('me.participations.confirmedAtText', {
                              time: formatEventDateTime(reg.registered_at),
                            })}
                          </span>
                        ) : null}
                      </div>
                      <Link
                        to={`/events/${reg.event.id}`}
                        className="participation-item-title"
                      >
                        {reg.event.title}
                      </Link>
                      <div className="text-sm text-muted mt-1 tabular-nums">
                        {formatDateRange(reg.event.starts_at, reg.event.ends_at)}
                      </div>

                      {effective === 'waitlisted' ? (
                        <div className="mt-2 text-xs text-subtle" role="note">
                          {t('notices.waitlist')}
                        </div>
                      ) : effective === 'waitlist_expired' ? (
                        <div className="mt-2 text-xs text-subtle">
                          {t('me.participations.noteWaitlistExpired')}
                        </div>
                      ) : reg.status === 'waitlisted' && effective === 'event_completed' ? (
                        <div className="mt-2 text-xs text-subtle">
                          {t('me.participations.noteWaitlistCompleted')}
                        </div>
                      ) : reg.status === 'waitlisted' && effective === 'event_cancelled' ? (
                        <div className="mt-2 text-xs text-subtle">
                          {t('me.participations.noteWaitlistCancelled')}
                        </div>
                      ) : effective === 'pending' && hasTargetedExtraPending ? (
                        <div className="mt-2 text-xs text-subtle" role="note">
                          {t('notices.extraSlotPending')}
                        </div>
                      ) : effective === 'pending' && promoted ? (
                        <div className="mt-2 text-xs text-subtle" role="note">
                          {t('me.participations.notePromotedPrefix')} {t('notices.promotion')}
                        </div>
                      ) : effective === 'pending' ? (
                        <div className="mt-2 text-xs text-subtle">
                          {t('me.participations.notePendingDefault')}
                        </div>
                      ) : effective === 'application_expired' ? (
                        <div className="mt-2 text-xs text-subtle">
                          {t('me.participations.noteAppExpired')}
                        </div>
                      ) : reg.status === 'pending' && effective === 'event_completed' ? (
                        <div className="mt-2 text-xs text-subtle">
                          {t('me.participations.noteAppCompleted')}
                        </div>
                      ) : reg.status === 'pending' && effective === 'event_cancelled' ? (
                        <div className="mt-2 text-xs text-subtle">
                          {t('me.participations.noteAppCancelled')}
                        </div>
                      ) : null}

                      {reg.application?.reason ? (
                        <div className="mt-2 text-xs note-box">
                          <strong>{t('me.participations.reasonPrefix')}</strong> {reg.application.reason}
                        </div>
                      ) : null}

                      {reg.application?.review_note ? (
                        <div
                          className={`mt-2 text-xs ${
                            reg.status === 'rejected' ? 'note-box-destructive' : 'note-box'
                          }`}
                        >
                          <strong>{t('me.participations.reviewNotePrefix')}</strong> {reg.application.review_note}
                        </div>
                      ) : null}
                    </div>

                    <div className="flex items-center gap-2 flex-wrap">
                      {canViewTicket ? (
                        <Link
                          to={`/me/participations/${encodeURIComponent(reg.id)}/ticket`}
                          className={
                            effective === 'registered'
                              ? 'btn btn-primary btn-sm'
                              : 'btn btn-outline btn-sm'
                          }
                        >
                          <Ticket size={14} aria-hidden="true" />
                          {t('me.participations.viewTicketBtn')}
                        </Link>
                      ) : null}
                      {canExportRowIcs ? (
                        <Button
                          variant="outline"
                          size="sm"
                          loading={downloadingIcsRowIds.has(reg.id)}
                          onClick={() => onDownloadRowIcs(reg.id, reg.event.id)}
                        >
                          <Calendar size={14} aria-hidden="true" />
                          {t('me.participations.downloadIcsBtn')}
                        </Button>
                      ) : null}
                      {canGiveFeedback ? (
                        <Link
                          to={`/events/${encodeURIComponent(reg.event.id)}?tab=feedback`}
                          className="btn btn-outline btn-sm"
                        >
                          <MessageSquare size={14} aria-hidden="true" />
                          {t('me.participations.giveFeedbackBtn')}
                        </Link>
                      ) : null}
                      <Link to={`/events/${reg.event.id}`} className="btn btn-secondary btn-sm">
                        {t('me.participations.viewEventBtn')}
                      </Link>
                      {canWithdrawPending ? (
                        <Button
                          variant="destructive-outline"
                          size="sm"
                          onClick={() => onRequestCancel(reg)}
                        >
                          {t('me.participations.withdrawBtn')}
                        </Button>
                      ) : null}
                      {canLeaveWaitlist ? (
                        <Button
                          variant="destructive-outline"
                          size="sm"
                          onClick={() => onRequestCancel(reg)}
                        >
                          {t('me.participations.leaveWaitlistBtn')}
                        </Button>
                      ) : null}
                      {canCancelConfirmed ? (
                        <Button
                          variant="destructive-outline"
                          size="sm"
                          onClick={() => onRequestCancel(reg)}
                        >
                          {t('me.participations.cancelRegBtn')}
                        </Button>
                      ) : null}
                      {canReapply ? (
                        <Link to={`/events/${reg.event.id}`} className="btn btn-outline btn-sm">
                          {t('me.participations.reapplyBtn')}
                        </Link>
                      ) : null}
                    </div>
                  </div>
                </Card>
              );
            })}
          </div>
          <Pagination meta={regs.meta} onPageChange={onPageChange} />
        </>
      )}
    </div>
  );
}

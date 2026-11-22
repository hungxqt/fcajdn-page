import { type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { Copy, Edit3, Globe, QrCode, Sliders, Trash2, XCircle } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { LoadingState } from '../ui/Feedback';
import { TextInput, TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import { Pagination } from '../ui/Pagination';
import { useI18n } from '../../i18n/I18nContext';
import {
  capacityAuditSourceLabel,
  eventStatusBadgeTone,
  eventStatusLabel,
  extraSlotStatusBadgeTone,
  extraSlotStatusLabel,
  formatDateRange,
  formatEventDateTime,
  formatLocationLabel,
  formatPendingAge,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from '../../lib/format';
import type {
  AdminEventCapacityView,
  AdminEventView,
  AttendeeSummaryView,
  EventView,
  ExtraSlotAllocationView,
  ExtraSlotStatusFilter,
  ListResponse,
  UserView,
} from '../../types/api';

export function AdminEventHeaderStats({
  event,
  attendeeSummary,
  user,
  nowMs,
  capacityBreakdown,
  capacityError,
  extraSlots,
  extraSlotsLoading,
  extraSlotsError,
  extraSlotFilter,
  adjustOpen,
  adjustCapacityInput,
  adjustVenueLimitInput,
  adjustReasonInput,
  adjustFieldErrors,
  adjustFormError,
  adjustSubmitting,
  revokeTarget,
  revokeReason,
  revokeError,
  revoking,
  onOpenClone,
  onOpenPublish,
  onOpenDelete,
  onOpenCancel,
  onOpenAdjustModal,
  onCloseAdjustModal,
  onAdjustCapacityInputChange,
  onAdjustVenueLimitInputChange,
  onAdjustReasonInputChange,
  onSubmitAdjustCapacity,
  onExtraSlotFilterChange,
  onExtraSlotsPageChange,
  onOpenRevokeModal,
  onCloseRevokeModal,
  onRevokeReasonChange,
  onSubmitRevoke,
}: {
  event: EventView | AdminEventView;
  attendeeSummary?: AttendeeSummaryView;
  user: UserView | null;
  nowMs: number;
  capacityBreakdown: AdminEventCapacityView | null;
  capacityError: string | null;
  extraSlots: ListResponse<ExtraSlotAllocationView> | null;
  extraSlotsLoading: boolean;
  extraSlotsError: string | null;
  extraSlotFilter: ExtraSlotStatusFilter;
  adjustOpen: boolean;
  adjustCapacityInput: string;
  adjustVenueLimitInput: string;
  adjustReasonInput: string;
  adjustFieldErrors: Record<string, string>;
  adjustFormError: string | null;
  adjustSubmitting: boolean;
  revokeTarget: ExtraSlotAllocationView | null;
  revokeReason: string;
  revokeError: string | null;
  revoking: boolean;
  onOpenClone: () => void;
  onOpenPublish: () => void;
  onOpenDelete: () => void;
  onOpenCancel: () => void;
  onOpenAdjustModal: () => void;
  onCloseAdjustModal: () => void;
  onAdjustCapacityInputChange: (val: string) => void;
  onAdjustVenueLimitInputChange: (val: string) => void;
  onAdjustReasonInputChange: (val: string) => void;
  onSubmitAdjustCapacity: (e: FormEvent) => void;
  onExtraSlotFilterChange: (filter: ExtraSlotStatusFilter) => void;
  onExtraSlotsPageChange: (page: number) => void;
  onOpenRevokeModal: (alloc: ExtraSlotAllocationView) => void;
  onCloseRevokeModal: () => void;
  onRevokeReasonChange: (val: string) => void;
  onSubmitRevoke: (e: FormEvent) => void;
}) {
  const { t } = useI18n();
  const eventStartedByClock = new Date(event.starts_at).getTime() <= nowMs;
  const isCapacityWriteLocked =
    event.status === 'completed' ||
    event.status === 'cancelled' ||
    (capacityBreakdown
      ? capacityBreakdown.is_expired
      : event.status === 'published' && eventStartedByClock);

  const capacityLockReason =
    event.status === 'completed'
      ? t('admin.events.stats.capLockCompleted')
      : event.status === 'cancelled'
        ? t('admin.events.stats.capLockCancelled')
        : isCapacityWriteLocked
          ? t('admin.events.stats.capLockStarted')
          : null;

  const oldestPendingAgeLabel = formatPendingAge(
    capacityBreakdown?.oldest_pending_age_seconds ?? null,
  );
  const pendingCount =
    attendeeSummary?.pending ??
    ('pending_application_count' in event ? event.pending_application_count : 0);
  const waitlistedCount =
    attendeeSummary?.waitlisted ??
    ('waitlisted_count' in event ? event.waitlisted_count : 0);

  return (
    <>
      <Card>
        <div className="flex items-start justify-between gap-4 flex-wrap">
          <div>
            <Badge tone={eventStatusBadgeTone(event.status)}>
              {eventStatusLabel(event.status)}
            </Badge>
            <h1 className="page-title mt-3">{event.title}</h1>
            <div className="text-sm text-muted mt-2 tabular-nums">
              {formatDateRange(event.starts_at, event.ends_at)} ·{' '}
              {formatLocationLabel(event.location)}
            </div>
            {event.location.online_url ? (
              <div className="text-xs text-subtle mt-1">
                {t('admin.events.stats.onlineUrlLabel', { url: event.location.online_url })}
              </div>
            ) : null}
          </div>

          <div className="flex items-center gap-2 flex-wrap">
            <Link
              to={`/admin/check-in?event_id=${encodeURIComponent(event.id)}`}
              className="btn btn-secondary btn-sm"
            >
              <QrCode size={14} aria-hidden="true" />
              {t('admin.events.stats.checkInShortBtn')}
            </Link>
            <Button variant="outline" size="sm" onClick={onOpenClone}>
              <Copy size={14} aria-hidden="true" />
              {t('admin.events.stats.cloneBtn')}
            </Button>
            {event.status === 'draft' || event.status === 'published' ? (
              <Link to={`/admin/events/${event.id}/edit`} className="btn btn-outline btn-sm">
                <Edit3 size={14} />
                {t('admin.events.stats.editBtn')}
              </Link>
            ) : null}
            {event.status === 'draft' ? (
              <>
                <Button size="sm" onClick={onOpenPublish}>
                  <Globe size={14} />
                  {t('admin.events.stats.publishShortBtn')}
                </Button>
                <Button
                  variant="destructive-outline"
                  size="sm"
                  onClick={onOpenDelete}
                >
                  <Trash2 size={14} />
                  {t('admin.events.stats.deleteDraftBtn')}
                </Button>
              </>
            ) : null}
            {event.status === 'published' ? (
              <Button
                variant="destructive-outline"
                size="sm"
                onClick={onOpenCancel}
              >
                <XCircle size={14} />
                {t('admin.events.stats.cancelBtn')}
              </Button>
            ) : null}
          </div>
        </div>

        <div className="mt-5 stats-auto-grid">
          <div className="stat-card">
            <div className="stat-label">{t('admin.events.stats.pendingTitle')}</div>
            <div className="stat-value">{pendingCount}</div>
            <Link
              to={`/admin/registrations?event_id=${encodeURIComponent(event.id)}`}
              className="text-xs link-underline mt-1 inline-block"
            >
              {t('admin.events.stats.openQueueLink')}
            </Link>
          </div>
          <div className="stat-card">
            <div className="stat-label">{t('admin.events.stats.waitlistTitle')}</div>
            <div className="stat-value">{waitlistedCount}</div>
            <Link
              to={`/admin/waitlist?event_id=${encodeURIComponent(event.id)}`}
              className="text-xs link-underline mt-1 inline-block"
            >
              {t('admin.events.stats.manageWaitlistLink')}
            </Link>
          </div>
          <div className="stat-card">
            <div className="stat-label">{t('admin.events.stats.confirmedStatLabel')}</div>
            <div className="stat-value">
              {event.registered_count} / {event.capacity}
            </div>
          </div>
          <div className="stat-card">
            <div className="stat-label">{t('admin.events.stats.seatsRemainingStatLabel')}</div>
            <div className="stat-value">{event.seats_remaining}</div>
          </div>
          <div className="stat-card">
            <div className="stat-label">{t('admin.events.stats.approvedSpeakersLabel')}</div>
            <div className="stat-value">
              {event.approved_speaker_count}
              {event.max_speakers ? ` / ${event.max_speakers}` : ''}
            </div>
          </div>
          <div className="stat-card">
            <div className="stat-label">{t('admin.events.stats.speakerWindowLabel')}</div>
            <div className="stat-value stat-value-sm">
              {event.speaker_application_window.enabled
                ? event.speaker_application_window.is_open
                  ? t('admin.events.stats.windowOpen')
                  : t('admin.events.stats.windowClosed')
                : t('admin.events.stats.windowOff')}
            </div>
          </div>
        </div>
      </Card>

      <Card>
        <div className="flex items-start justify-between gap-4 flex-wrap mb-4">
          <div>
            <h2 className="section-title mb-1">{t('admin.events.stats.capSectionHeading')}</h2>
            <p className="text-xs text-subtle m-0">{t('admin.events.stats.capSectionSubtitle')}</p>
          </div>
          <div className="flex flex-col items-end gap-1">
            <Button
              size="sm"
              variant="outline"
              disabled={isCapacityWriteLocked}
              onClick={onOpenAdjustModal}
            >
              <Sliders size={14} aria-hidden="true" />
              {t('admin.events.stats.adjustCapBtn')}
            </Button>
            {capacityLockReason ? (
              <span className="text-xs text-subtle">{capacityLockReason}</span>
            ) : null}
          </div>
        </div>

        {capacityError ? <Alert tone="destructive" className="mb-3">{capacityError}</Alert> : null}

        {capacityBreakdown ? (
          <div className="flex flex-col gap-4">
            <div className="capacity-ledger-grid">
              <div className="capacity-ledger-box tabular-nums">
                <div className="flex items-center justify-between gap-2">
                  <h3 className="card-subtitle-inline">{t('admin.events.stats.generalBoxHeading')}</h3>
                  {capacityBreakdown.stalled_pending_count > 0 ? (
                    <Badge tone="destructive">
                      {t('admin.events.stats.stalledCountBadge', {
                        count: capacityBreakdown.stalled_pending_count,
                      })}
                    </Badge>
                  ) : null}
                </div>
                <div className="capacity-metric-row">
                  <span className="text-muted">{t('admin.events.stats.baseCapLabel')}</span>
                  <strong>{capacityBreakdown.base_capacity}</strong>
                </div>
                <div className="capacity-metric-row">
                  <span className="text-muted">{t('admin.events.stats.venueLimitLabel')}</span>
                  <strong>
                    {capacityBreakdown.venue_capacity_limit !== null
                      ? capacityBreakdown.venue_capacity_limit
                      : t('admin.events.stats.venueLimitSystem', {
                          limit: capacityBreakdown.effective_venue_limit,
                        })}
                  </strong>
                </div>
                <div className="capacity-metric-row">
                  <span className="text-muted">{t('admin.events.stats.generalConfirmedLabel')}</span>
                  <strong>
                    {t('admin.events.stats.generalConfirmedValue', {
                      registered: capacityBreakdown.general_registered_count,
                      base: capacityBreakdown.base_capacity,
                    })}
                  </strong>
                </div>
                <div className="capacity-metric-row">
                  <span className="text-muted">{t('admin.events.stats.generalOpenSeatsLabel')}</span>
                  <strong>{capacityBreakdown.general_seats_remaining}</strong>
                </div>
                <div className="capacity-metric-row">
                  <span className="text-muted">{t('admin.events.stats.eligiblePendingLabel')}</span>
                  <span>
                    <strong>{capacityBreakdown.eligible_general_pending_count}</strong>{' '}
                    {t('admin.events.stats.openReviewSlotsParen', {
                      count: capacityBreakdown.open_general_review_slots,
                    })}
                  </span>
                </div>
                {capacityBreakdown.over_staged_general_pending_count > 0 ? (
                  <div className="capacity-metric-row">
                    <span className="text-destructive">{t('admin.events.stats.overStagedLabel')}</span>
                    <strong className="text-destructive">
                      {capacityBreakdown.over_staged_general_pending_count}
                    </strong>
                  </div>
                ) : null}
                <div className="capacity-metric-row">
                  <span className="text-muted">{t('admin.events.stats.eligibleWaitlistLabel')}</span>
                  <span>
                    <strong>{capacityBreakdown.eligible_waitlist_count}</strong>{' '}
                    <Link
                      to={`/admin/waitlist?event_id=${encodeURIComponent(event.id)}`}
                      className="text-xs link-underline"
                    >
                      {t('admin.events.stats.viewWaitlistLink')}
                    </Link>
                  </span>
                </div>
                {!capacityBreakdown.is_expired && oldestPendingAgeLabel ? (
                  <div className="capacity-metric-row">
                    <span className="text-muted">
                      {t('admin.events.stats.oldestPendingLabel', {
                        hours: capacityBreakdown.pending_review_threshold_hours,
                      })}
                    </span>
                    <strong>{oldestPendingAgeLabel}</strong>
                  </div>
                ) : null}
              </div>

              <div className="capacity-ledger-box tabular-nums">
                <div className="flex items-center justify-between gap-2">
                  <h3 className="card-subtitle-inline">{t('admin.events.stats.extraBoxHeading')}</h3>
                  {capacityBreakdown.is_expired ? (
                    <Badge tone="outline">{t('admin.events.stats.lockedAllocBadge')}</Badge>
                  ) : null}
                </div>
                <div className="capacity-metric-row">
                  <span className="text-muted">{t('admin.events.stats.activeAllocLabel')}</span>
                  <strong>{capacityBreakdown.active_allocated_extra_count}</strong>
                </div>
                <div className="capacity-metric-row">
                  <span className="text-muted">{t('admin.events.stats.consumedAllocLabel')}</span>
                  <strong>{capacityBreakdown.consumed_extra_count}</strong>
                </div>
                <div className="capacity-metric-row">
                  <span className="text-muted">{t('admin.events.stats.expiredAllocLabel')}</span>
                  <strong>{capacityBreakdown.expired_extra_count}</strong>
                </div>
                <div className="capacity-metric-row">
                  <span className="text-muted">{t('admin.events.stats.releasedAllocLabel')}</span>
                  <strong>{capacityBreakdown.released_extra_count}</strong>
                </div>
                <div className="capacity-metric-row">
                  <span className="text-muted">{t('admin.events.stats.effectiveCapLabel')}</span>
                  <strong>{capacityBreakdown.effective_capacity}</strong>
                </div>
                <div className="capacity-metric-row">
                  <span className="text-muted">{t('admin.events.stats.totalConfirmedAttendeesLabel')}</span>
                  <strong>{capacityBreakdown.total_registered_count}</strong>
                </div>
              </div>
            </div>

            {capacityBreakdown.is_expired && capacityBreakdown.expired_extra_count > 0 ? (
              <Alert tone="info">
                {t('admin.events.stats.expiredExtraBefore', {
                  count: capacityBreakdown.expired_extra_count,
                })}
                <strong>{t('admin.events.stats.expiredExtraStrong')}</strong>
                {t('admin.events.stats.expiredExtraAfter')}
              </Alert>
            ) : null}

            {capacityBreakdown.recent_audits.length > 0 ? (
              <div>
                <h3 className="card-subtitle">{t('admin.events.stats.recentAuditsHeading')}</h3>
                <ul className="audit-trail-list">
                  {capacityBreakdown.recent_audits.map((audit) => (
                    <li key={audit.id} className="audit-trail-item tabular-nums">
                      <div className="flex items-center justify-between gap-2 flex-wrap">
                        <span>
                          <strong>{audit.actor.name}</strong> ·{' '}
                          <Badge tone="outline">
                            {capacityAuditSourceLabel(audit.source_endpoint)}
                          </Badge>{' '}
                          · {t('admin.events.stats.auditCapChange')}{' '}
                          <strong>{audit.previous_capacity}</strong> →{' '}
                          <strong>{audit.new_capacity}</strong>
                          {audit.previous_venue_limit !== audit.new_venue_limit ? (
                            <>
                              {' '}
                              · {t('admin.events.stats.auditVenueChange')}{' '}
                              <strong>
                                {audit.previous_venue_limit ?? t('admin.events.stats.unlimited')}
                              </strong>{' '}
                              →{' '}
                              <strong>
                                {audit.new_venue_limit ?? t('admin.events.stats.unlimited')}
                              </strong>
                            </>
                          ) : null}
                          {audit.auto_promoted_count > 0
                            ? t('admin.events.stats.auditAutoPromoted', {
                                count: audit.auto_promoted_count,
                              })
                            : ''}
                        </span>
                        <span className="text-subtle">{formatEventDateTime(audit.created_at)}</span>
                      </div>
                      <div className="text-secondary pre-wrap-break">
                        {t('admin.events.stats.auditReasonLabel', { reason: audit.reason })}
                      </div>
                    </li>
                  ))}
                </ul>
              </div>
            ) : null}
          </div>
        ) : null}

        <hr className="divider" />

        <div className="flex items-center justify-between gap-3 flex-wrap mb-3">
          <h3 className="card-subtitle-inline">{t('admin.events.stats.extraListHeading')}</h3>
          <div className="flex items-center gap-2 flex-wrap">
            <select
              aria-label={t('admin.events.stats.extraFilterAria')}
              className="select select-inline"
              value={extraSlotFilter}
              onChange={(e) =>
                onExtraSlotFilterChange(e.target.value as ExtraSlotStatusFilter)
              }
            >
              <option value="all">{t('common.all')}</option>
              <option value="active">{t('admin.events.stats.optActive')}</option>
              <option value="consumed">{t('admin.events.stats.optConsumed')}</option>
              <option value="expired">{t('admin.events.stats.optExpired')}</option>
              <option value="revoked">{t('admin.events.stats.optRevoked')}</option>
              <option value="released_rejected">{t('admin.events.stats.optRelRejected')}</option>
              <option value="released_withdrawn">{t('admin.events.stats.optRelWithdrawn')}</option>
              <option value="released_cancelled">{t('admin.events.stats.optRelCancelled')}</option>
              <option value="voided_event_cancelled">{t('admin.events.stats.optVoidedCancelled')}</option>
            </select>
            {event.status === 'published' && !isCapacityWriteLocked ? (
              <Link
                to={`/admin/waitlist?event_id=${encodeURIComponent(event.id)}`}
                className="btn btn-secondary btn-sm"
              >
                {t('admin.events.stats.grantFromWaitlistLink')}
              </Link>
            ) : null}
          </div>
        </div>

        {extraSlotsError ? (
          <Alert tone="destructive" className="mb-3">
            {extraSlotsError}
          </Alert>
        ) : null}

        {extraSlotsLoading && !extraSlots ? (
          <LoadingState label={t('admin.events.stats.loadingExtraSlots')} />
        ) : !extraSlots || extraSlots.data.length === 0 ? (
          <p className="text-sm text-muted m-0">{t('admin.events.stats.emptyExtraSlots')}</p>
        ) : (
          <div className="flex flex-col gap-3">
            <div className="table-wrap" tabIndex={0} role="region" aria-label={t('tables.regions.eventExtraSlots')}>
              <table className="table table-responsive-cards" aria-label={t('tables.regions.eventExtraSlots')}>
                <thead>
                  <tr>
                    <th scope="col">{t('tables.cols.applicant')}</th>
                    <th scope="col">{t('tables.cols.slotStatus')}</th>
                    <th scope="col">{t('tables.cols.applicationStatus')}</th>
                    <th scope="col">{t('tables.cols.grantAndAudit')}</th>
                    <th scope="col">{t('tables.cols.actions')}</th>
                  </tr>
                </thead>
                <tbody>
                  {extraSlots.data.map((alloc) => {
                    const allocKey = alloc.id || alloc.registration_id;
                    const isSelf = Boolean(user && alloc.beneficiary.id === user.id);
                    const canRevoke =
                      alloc.effective_status === 'allocated' &&
                      event.status === 'published' &&
                      !isCapacityWriteLocked &&
                      !isSelf;
                    const revokeDisabledNote = isSelf
                      ? t('admin.events.stats.revokeSelfDisabled')
                      : alloc.status === 'allocated' &&
                          (alloc.effective_status === 'expired' || isCapacityWriteLocked)
                        ? t('admin.events.stats.revokeExpiredDisabled')
                        : alloc.effective_status === 'consumed'
                          ? t('admin.events.stats.revokeConsumedDisabled')
                          : null;

                    return (
                      <tr key={allocKey}>
                        <td data-label={t('tables.cols.applicant')}>
                          <div className="font-medium">{alloc.beneficiary.name}</div>
                          <div className="text-xs text-muted">{alloc.beneficiary.email}</div>
                          <Link
                            to={`/admin/registrations/${encodeURIComponent(alloc.registration_id)}`}
                            className="text-xs link-underline mt-1 inline-block"
                          >
                            {t('admin.events.stats.viewAppLink')}
                          </Link>
                        </td>
                        <td data-label={t('tables.cols.slotStatus')}>
                          <Badge tone={extraSlotStatusBadgeTone(alloc.effective_status)}>
                            {extraSlotStatusLabel(alloc.effective_status)}
                          </Badge>
                          {alloc.original_fifo_position ? (
                            <div className="text-xs text-subtle mt-1 tabular-nums">
                              {t('admin.events.stats.origWaitlistPos', {
                                pos: alloc.original_fifo_position,
                              })}
                            </div>
                          ) : null}
                        </td>
                        <td data-label={t('tables.cols.applicationStatus')}>
                          <Badge tone={registrationStatusBadgeTone(alloc.participation_status)}>
                            {registrationStatusLabel(
                              alloc.participation_status,
                              alloc.participation_status,
                            )}
                          </Badge>
                        </td>
                        <td data-label={t('tables.cols.grantAndAudit')} className="text-xs text-muted cell-max-280">
                          <div>
                            <strong>{t('admin.events.stats.grantedByPrefix')}</strong>{' '}
                            {alloc.granted_by.name} ({formatEventDateTime(alloc.created_at)})
                          </div>
                          <div className="mt-1 pre-wrap-break">
                            <strong>{t('admin.events.stats.grantReasonPrefix')}</strong>{' '}
                            {alloc.grant_reason}
                          </div>
                          {alloc.fifo_override && alloc.fifo_override_reason ? (
                            <div className="mt-1 pre-wrap-break">
                              <strong>{t('admin.events.stats.fifoOverrideColon')}</strong>{' '}
                              {alloc.fifo_override_reason}
                            </div>
                          ) : null}
                          {alloc.revoked_by && alloc.revoked_reason ? (
                            <div className="mt-1 text-destructive pre-wrap-break">
                              <strong>
                                {t('admin.events.stats.revokedByPrefix', {
                                  name: alloc.revoked_by.name,
                                })}
                              </strong>{' '}
                              {alloc.revoked_reason}
                            </div>
                          ) : null}
                        </td>
                        <td data-label={t('tables.cols.actions')}>
                          <div className="flex flex-col gap-1">
                            {alloc.status === 'allocated' ||
                            alloc.effective_status === 'allocated' ? (
                              <Button
                                size="sm"
                                variant="destructive-outline"
                                disabled={!canRevoke}
                                onClick={() => onOpenRevokeModal(alloc)}
                              >
                                {t('admin.events.stats.revokeSlotBtn')}
                              </Button>
                            ) : (
                              <span className="text-xs text-subtle">{t('common.emptyDash')}</span>
                            )}
                            {revokeDisabledNote ? (
                              <span className="text-xs text-subtle">{revokeDisabledNote}</span>
                            ) : null}
                          </div>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
            <Pagination meta={extraSlots.meta} onPageChange={onExtraSlotsPageChange} />
          </div>
        )}
      </Card>

      <Modal
        open={adjustOpen}
        title={t('admin.events.stats.adjustModalTitle')}
        onClose={() => !adjustSubmitting && onCloseAdjustModal()}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={onCloseAdjustModal}
              disabled={adjustSubmitting}
            >
              {t('common.cancel')}
            </Button>
            <Button
              type="submit"
              form="adjust-capacity-form"
              loading={adjustSubmitting}
            >
              {t('admin.events.stats.adjustSaveBtn')}
            </Button>
          </>
        }
      >
        <form
          id="adjust-capacity-form"
          className="form-stack"
          onSubmit={onSubmitAdjustCapacity}
          noValidate
        >
          {adjustFormError ? <Alert tone="destructive">{adjustFormError}</Alert> : null}
          <Alert tone="info">{t('admin.events.stats.adjustInfoAlert')}</Alert>
          <TextInput
            id="adjust-base-capacity"
            type="number"
            min={1}
            max={100000}
            label={t('admin.events.stats.adjustCapLabel')}
            required
            value={adjustCapacityInput}
            onChange={(e) => onAdjustCapacityInputChange(e.target.value)}
            error={adjustFieldErrors.capacity || undefined}
            hint={
              capacityBreakdown
                ? t('admin.events.stats.adjustCapHint', {
                    count: capacityBreakdown.general_registered_count,
                  })
                : undefined
            }
          />
          <TextInput
            id="adjust-venue-limit"
            type="number"
            min={1}
            max={100000}
            label={t('admin.events.stats.venueLimitFieldLabel')}
            placeholder={t('admin.events.stats.venueLimitPlaceholder')}
            value={adjustVenueLimitInput}
            onChange={(e) => onAdjustVenueLimitInputChange(e.target.value)}
            error={adjustFieldErrors.venue_capacity_limit || undefined}
            hint={t('admin.events.stats.venueLimitHint')}
          />
          <TextareaField
            id="adjust-capacity-reason"
            label={t('admin.events.stats.adjustReasonLabel')}
            required
            rows={3}
            placeholder={t('admin.events.stats.adjustReasonPlaceholder')}
            value={adjustReasonInput}
            onChange={(e) => onAdjustReasonInputChange(e.target.value)}
            error={adjustFieldErrors.reason || undefined}
            hint={t('admin.events.stats.adjustReasonHint')}
          />
        </form>
      </Modal>

      <Modal
        open={revokeTarget !== null}
        title={t('admin.events.stats.revokeModalTitle')}
        onClose={() => !revoking && onCloseRevokeModal()}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={onCloseRevokeModal}
              disabled={revoking}
            >
              {t('common.cancel')}
            </Button>
            <Button
              type="submit"
              form="revoke-extra-slot-form"
              variant="destructive"
              loading={revoking}
            >
              {t('admin.events.stats.revokeModalConfirmBtn')}
            </Button>
          </>
        }
      >
        <form
          id="revoke-extra-slot-form"
          className="form-stack"
          onSubmit={onSubmitRevoke}
          noValidate
        >
          <Alert tone="warning">
            {t('admin.events.stats.revokeAlertBefore')}
            <strong>{revokeTarget?.beneficiary.name}</strong>
            {t('admin.events.stats.revokeAlertAfter')}
          </Alert>
          <TextareaField
            id="revoke-extra-slot-reason"
            label={t('admin.events.stats.revokeFieldLabel')}
            required
            rows={3}
            placeholder={t('admin.events.stats.revokeFieldPlaceholder')}
            value={revokeReason}
            onChange={(e) => onRevokeReasonChange(e.target.value)}
            error={revokeError ?? undefined}
            hint={t('admin.events.stats.revokeFieldHint')}
          />
        </form>
      </Modal>
    </>
  );
}

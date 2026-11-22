import { useCallback, useEffect, useState, type FormEvent } from 'react';
import { Link, useParams } from 'react-router-dom';
import {
  ArrowLeft,
  Calendar,
  CheckCircle2,
  Mail,
  PlusCircle,
  RotateCcw,
  User as UserIcon,
  XCircle,
} from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { ApplicantAttendanceBadge } from '../../components/admin/ApplicantAttendanceBadge';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { TextareaField } from '../../components/ui/FormFields';
import { Modal } from '../../components/ui/Modal';
import { useSafeAuthUser } from '../../components/admin/useSafeAuthUser';
import { ApiError, apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage, readErrorNumber } from '../../lib/errors';
import {
  approveBlockedReasonLabel,
  capacitySourceLabel,
  computeEffectiveRegistrationStatus,
  eventStatusLabel,
  extraSlotStatusBadgeTone,
  extraSlotStatusLabel,
  formatEventDateTime,
  formatPendingAge,
  getExtraSlotPendingNotice,
  promotionModeLabel,
  queueCategoryLabel,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from '../../lib/format';
import { countChars, REVIEW_NOTE_MAX, validateReviewNote } from '../../lib/validation';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { useI18n } from '../../i18n/I18nContext';
import type {
  AdminRegistrationView,
  ExtraSlotAllocationView,
  GrantExtraSlotsResult,
} from '../../types/api';

export function AdminRegistrationDetailPage() {
  const { registrationId } = useParams<{ registrationId: string }>();
  const { locale, t } = useI18n();
  const user = useSafeAuthUser();

  const [registration, setRegistration] = useState<AdminRegistrationView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  useDocumentTitle(
    registration
      ? t('routes.adminRegistrationDetailPrefix', { name: registration.applicant.name })
      : t('admin.registrations.detail.titleFallbackExact'),
  );

  const [approveNote, setApproveNote] = useState('');
  const [rejectNote, setRejectNote] = useState('');
  const [approveNoteError, setApproveNoteError] = useState<string | null>(null);
  const [rejectNoteError, setRejectNoteError] = useState<string | null>(null);

  const [submitting, setSubmitting] = useState<'approve' | 'reject' | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);

  // Priority Override Modal (API-50)
  const [priorityModalOpen, setPriorityModalOpen] = useState(false);
  const [overrideReason, setOverrideReason] = useState('');
  const [overrideReasonError, setOverrideReasonError] = useState<string | null>(null);
  const [overrideModalError, setOverrideModalError] = useState<string | null>(null);
  const [overrideRankHint, setOverrideRankHint] = useState<{
    rank: number | null;
    ahead: number | null;
  }>({ rank: null, ahead: null });

  // Grant Extra Slot Modal (API-86)
  const [grantModalOpen, setGrantModalOpen] = useState(false);
  const [grantReason, setGrantReason] = useState('');
  const [grantError, setGrantError] = useState<string | null>(null);
  const [grantSubmitting, setGrantSubmitting] = useState(false);

  // Revoke Extra Slot Modal (API-88)
  const [revokeModalOpen, setRevokeModalOpen] = useState(false);
  const [revokeReason, setRevokeReason] = useState('');
  const [revokeError, setRevokeError] = useState<string | null>(null);
  const [revokeSubmitting, setRevokeSubmitting] = useState(false);

  const [nowMs, setNowMs] = useState(() => Date.now());

  const load = useCallback(async () => {
    if (!registrationId) return;
    await Promise.resolve();
    setLoading(true);
    setLoadError(null);
    try {
      const res = await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(registrationId)}`,
      );
      setRegistration(res);
      setNowMs(Date.now());
    } catch (err) {
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      setLoading(false);
    }
  }, [registrationId]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void load();
    });
    return () => {
      active = false;
    };
  }, [load]);

  const openPriorityModal = (rank?: number | null, ahead?: number | null) => {
    setOverrideRankHint({
      rank: rank ?? registration?.priority_rank ?? null,
      ahead: ahead ?? registration?.ahead_count ?? null,
    });
    setOverrideReason('');
    setOverrideReasonError(null);
    setOverrideModalError(null);
    setPriorityModalOpen(true);
  };

  const handleApprove = async () => {
    if (!registration) return;
    setActionError(null);
    setActionSuccess(null);
    setApproveNoteError(null);

    const errMsg = validateReviewNote(approveNote, false, locale);
    if (errMsg) {
      setApproveNoteError(errMsg);
      return;
    }

    const trimmedNote = approveNote.trim();
    setSubmitting('approve');
    try {
      const updated = await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(registration.id)}/approve`,
        {
          method: 'POST',
          body: trimmedNote ? { review_note: trimmedNote } : {},
        },
      );
      setRegistration(updated);
      setApproveNote('');
      setActionSuccess(t('admin.registrations.detail.approveSuccessExact'));
    } catch (err) {
      if (err instanceof ApiError && err.status === 409 && err.code === 'approval_priority_violation') {
        const rank = readErrorNumber(err.errors, 'priority_rank') ?? registration.priority_rank ?? null;
        const ahead = readErrorNumber(err.errors, 'ahead_count') ?? registration.ahead_count ?? null;
        openPriorityModal(rank, ahead);
        void load();
        return;
      }
      const fields = extractFieldErrors(err, locale);
      if (fields.review_note) {
        setApproveNoteError(fields.review_note);
      }
      setActionError(getFriendlyErrorMessage(err, locale));
      if (err instanceof ApiError && err.status === 409) {
        await load();
      }
    } finally {
      setSubmitting(null);
    }
  };

  const handlePriorityOverrideSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!registration) return;
    setOverrideReasonError(null);
    setOverrideModalError(null);

    const cleanOverride = overrideReason.trim();
    const overrideLen = countChars(cleanOverride);
    if (overrideLen < 1 || overrideLen > 500) {
      setOverrideReasonError(t('admin.registrations.detail.overrideReasonErr'));
      return;
    }

    const noteErr = validateReviewNote(approveNote, false, locale);
    if (noteErr) {
      setApproveNoteError(noteErr);
      setOverrideModalError(noteErr);
      return;
    }

    const trimmedNote = approveNote.trim();
    setSubmitting('approve');
    try {
      const updated = await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(registration.id)}/approve`,
        {
          method: 'POST',
          body: {
            override_priority: true,
            override_reason: cleanOverride,
            ...(trimmedNote ? { review_note: trimmedNote } : {}),
          },
        },
      );
      setRegistration(updated);
      setApproveNote('');
      setPriorityModalOpen(false);
      setActionSuccess(t('admin.registrations.detail.overrideSuccess'));
    } catch (err) {
      const fields = extractFieldErrors(err, locale);
      if (fields.override_reason) {
        setOverrideReasonError(fields.override_reason);
      }
      if (fields.review_note) {
        setApproveNoteError(fields.review_note);
      }
      setOverrideModalError(getFriendlyErrorMessage(err, locale));
      if (err instanceof ApiError && err.status === 409) {
        void load();
      }
    } finally {
      setSubmitting(null);
    }
  };

  const handleReject = async () => {
    if (!registration) return;
    setActionError(null);
    setActionSuccess(null);
    setRejectNoteError(null);

    const errMsg = validateReviewNote(rejectNote, true, locale);
    if (errMsg) {
      setRejectNoteError(errMsg);
      return;
    }

    setSubmitting('reject');
    try {
      const updated = await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(registration.id)}/reject`,
        {
          method: 'POST',
          body: { review_note: rejectNote.trim() },
        },
      );
      setRegistration(updated);
      setRejectNote('');
      setActionSuccess(t('admin.registrations.detail.rejectSuccess'));
    } catch (err) {
      const fields = extractFieldErrors(err, locale);
      if (fields.review_note) {
        setRejectNoteError(fields.review_note);
      }
      setActionError(getFriendlyErrorMessage(err, locale));
      if (err instanceof ApiError && err.status === 409) {
        await load();
      }
    } finally {
      setSubmitting(null);
    }
  };

  const handleGrantExtraSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!registration) return;
    const cleanReason = grantReason.trim();
    const len = countChars(cleanReason);
    if (len < 1 || len > 500) {
      setGrantError(t('admin.registrations.detail.grantReasonErr'));
      return;
    }

    setGrantSubmitting(true);
    setGrantError(null);
    try {
      await apiFetch<GrantExtraSlotsResult>(
        `/api/v1/admin/events/${encodeURIComponent(registration.event.id)}/extra-slots`,
        {
          method: 'POST',
          body: {
            registration_ids: [registration.id],
            grant_reason: cleanReason,
          },
        },
      );
      setGrantModalOpen(false);
      setGrantReason('');
      setActionSuccess(t('admin.registrations.detail.grantSuccessExact'));
      await load();
    } catch (err) {
      const fields = extractFieldErrors(err, locale);
      setGrantError(fields.grant_reason ?? getFriendlyErrorMessage(err, locale));
      if (err instanceof ApiError && err.status === 409) {
        void load();
      }
    } finally {
      setGrantSubmitting(false);
    }
  };

  const handleRevokeExtraSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const allocId = registration?.extra_slot?.allocation_id;
    if (!registration || !allocId) return;
    const cleanReason = revokeReason.trim();
    const len = countChars(cleanReason);
    if (len < 1 || len > 500) {
      setRevokeError(t('admin.registrations.detail.revokeReasonErr'));
      return;
    }

    setRevokeSubmitting(true);
    setRevokeError(null);
    try {
      await apiFetch<ExtraSlotAllocationView>(
        `/api/v1/admin/extra-slots/${encodeURIComponent(allocId)}/revoke`,
        {
          method: 'POST',
          body: { reason: cleanReason },
        },
      );
      setRevokeModalOpen(false);
      setRevokeReason('');
      setActionSuccess(t('admin.registrations.detail.revokeSuccessExact'));
      await load();
    } catch (err) {
      const fields = extractFieldErrors(err, locale);
      setRevokeError(fields.reason ?? getFriendlyErrorMessage(err, locale));
      if (err instanceof ApiError && err.status === 409) {
        void load();
      }
    } finally {
      setRevokeSubmitting(false);
    }
  };

  if (loading && !registration) {
    return <LoadingState label={t('admin.registrations.detail.loading')} />;
  }

  if (loadError) {
    return (
      <div className="flex flex-col gap-4">
        <Link to="/admin/registrations" className="btn btn-outline btn-sm w-fit">
          <ArrowLeft size={14} />
          <span>{t('admin.registrations.detail.backShort')}</span>
        </Link>
        <Alert
          tone="destructive"
          title={t('admin.registrations.detail.loadErrorTitle')}
          action={
            <Button size="sm" variant="secondary" onClick={load}>
              {t('common.retry')}
            </Button>
          }
        >
          {loadError}
        </Alert>
      </div>
    );
  }

  if (!registration) {
    return <EmptyState title={t('admin.registrations.detail.notFoundTitle')} />;
  }

  const effectiveStatus = computeEffectiveRegistrationStatus(
    registration.status,
    registration.event.status,
    registration.event.starts_at,
    registration.effective_status,
    nowMs,
  );
  const eventStartsMs = new Date(registration.event.starts_at).getTime();
  const isPastOrInactiveEvent =
    effectiveStatus === 'application_expired' ||
    effectiveStatus === 'waitlist_expired' ||
    effectiveStatus === 'event_completed' ||
    effectiveStatus === 'event_cancelled' ||
    registration.event.status !== 'published' ||
    (Number.isFinite(eventStartsMs) && eventStartsMs <= nowMs);

  // Never mark past/started/completed/cancelled applications as stalled
  const isStalledLive = Boolean(
    registration.is_stalled && registration.status === 'pending' && !isPastOrInactiveEvent,
  );
  const livePendingAge =
    !isPastOrInactiveEvent && registration.status === 'pending'
      ? formatPendingAge(registration.pending_age_seconds, locale)
      : null;

  const resolvedCategory =
    registration.queue_category ??
    (registration.extra_slot || registration.capacity_source === 'targeted_extra'
      ? 'targeted_extra'
      : registration.application?.waitlisted_at
        ? 'promoted_waitlist'
        : 'direct_pending');
  const promoModeText = promotionModeLabel(registration.application?.promotion_mode, locale);
  const confirmedSourceText = capacitySourceLabel(registration.capacity_source, locale);

  const blockedLabel = approveBlockedReasonLabel(
    registration.review.approve_blocked_reason,
    locale,
  );
  const approveCharCount = countChars(approveNote.trim());
  const rejectCharCount = countChars(rejectNote.trim());
  const canReviewPendingPublished =
    registration.status === 'pending' && registration.event.status === 'published';

  const canApproveWithPriorityOverride = Boolean(
    canReviewPendingPublished &&
      !isPastOrInactiveEvent &&
      !registration.review.can_approve &&
      registration.review.can_approve_with_priority_override,
  );

  const isOwnApplication =
    Boolean(user && user.id === registration.applicant.id) ||
    registration.review.approve_blocked_reason === 'own_application';

  const extraSlotEffectiveStatus =
    registration.extra_slot?.effective_status ?? registration.extra_slot?.status ?? null;
  const hasActiveAllocatedExtraSlot =
    extraSlotEffectiveStatus === 'allocated' && !isPastOrInactiveEvent;
  const canGrantExtraSlot = Boolean(
    registration.status === 'pending' &&
      !isPastOrInactiveEvent &&
      registration.applicant.status === 'active' &&
      !isOwnApplication &&
      !hasActiveAllocatedExtraSlot &&
      extraSlotEffectiveStatus !== 'consumed',
  );
  const canRevokeExtraSlot = Boolean(
    registration.status === 'pending' &&
      registration.extra_slot &&
      hasActiveAllocatedExtraSlot &&
      !isOwnApplication,
  );

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <Link to="/admin/registrations" className="btn btn-outline btn-sm">
          <ArrowLeft size={14} />
          <span>{t('admin.registrations.detail.backShort')}</span>
        </Link>
        <Link to={`/admin/events/${registration.event.id}`} className="btn btn-outline btn-sm">
          {t('admin.registrations.detail.viewEventBtn')}
        </Link>
      </div>

      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}

      <Card>
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex flex-col gap-2">
            <div className="pill-balance-row">
              <Badge tone={registrationStatusBadgeTone(effectiveStatus)}>
                {registrationStatusLabel(effectiveStatus, registration.status, locale)}
              </Badge>
              <Badge tone="outline">
                {t('admin.registrations.detail.eventBadgePrefix', {
                  status: eventStatusLabel(registration.event.status, locale),
                })}
              </Badge>
              <Badge tone={resolvedCategory === 'targeted_extra' ? 'ink' : 'neutral'}>
                {queueCategoryLabel(resolvedCategory, locale)}
                {resolvedCategory === 'promoted_waitlist' &&
                registration.application?.original_waitlist_position
                  ? ` (#${registration.application.original_waitlist_position})`
                  : ''}
              </Badge>
              {confirmedSourceText && registration.status === 'registered' ? (
                <Badge tone="outline">
                  {t('admin.registrations.detail.capacitySourceBadgePrefix', {
                    source: confirmedSourceText,
                  })}
                </Badge>
              ) : null}
              {!isPastOrInactiveEvent &&
              registration.status === 'pending' &&
              typeof registration.priority_rank === 'number' ? (
                <Badge tone="ink" className="tabular-nums">
                  {t('admin.registrations.detail.priorityBadge', {
                    rank: registration.priority_rank,
                  })}
                </Badge>
              ) : null}
              {isStalledLive ? (
                <Badge tone="destructive">{t('admin.registrations.detail.stalledBadge')}</Badge>
              ) : null}
            </div>
            <h1 className="page-title page-title-sm">
              {t('admin.registrations.detail.headingEventPrefix', {
                title: registration.event.title,
              })}
            </h1>
            <div className="flex flex-wrap gap-4 text-xs text-muted tabular-nums">
              <span>
                {t('admin.registrations.detail.metaSubmitted', {
                  time: formatEventDateTime(registration.applied_at, locale),
                })}
              </span>
              {livePendingAge ? (
                <span>
                  {t('admin.registrations.detail.metaPendingAge', { age: livePendingAge })}
                </span>
              ) : null}
              <span>
                {t('admin.registrations.detail.metaConfirmedAt')}{' '}
                {registration.registered_at
                  ? formatEventDateTime(registration.registered_at, locale)
                  : '—'}
              </span>
              {registration.cancelled_at ? (
                <span>
                  {t('admin.registrations.detail.metaCancelledAt', {
                    time: formatEventDateTime(registration.cancelled_at, locale),
                  })}
                </span>
              ) : null}
            </div>
          </div>
        </div>
      </Card>

      {effectiveStatus === 'application_expired' ? (
        <Alert tone="warning" title={t('admin.registrations.detail.expiredTitle')}>
          {t('admin.registrations.detail.expiredBody')}
        </Alert>
      ) : null}

      {registration.status === 'pending' && registration.event.status !== 'published' ? (
        <Alert tone="info" title={t('admin.registrations.detail.notOpenTitle')}>
          {t('admin.registrations.detail.notOpenBody', {
            status: eventStatusLabel(registration.event.status, locale).toLowerCase(),
          })}
        </Alert>
      ) : null}

      {canReviewPendingPublished && registration.review.approve_blocked_reason === 'own_application' ? (
        <Alert tone="warning" title={t('admin.registrations.detail.ownTitle')}>
          {t('admin.registrations.detail.ownBody')}
        </Alert>
      ) : null}

      {canReviewPendingPublished &&
      registration.review.approve_blocked_reason === 'applicant_not_active' ? (
        <Alert tone="warning" title={t('admin.registrations.detail.inactiveApplicantTitle')}>
          {t('admin.registrations.detail.inactiveApplicantBody')}
        </Alert>
      ) : null}

      {canReviewPendingPublished && registration.review.approve_blocked_reason === 'event_full' ? (
        <Alert tone="warning" title={t('admin.registrations.detail.fullTitle')}>
          {t('admin.registrations.detail.fullBody', {
            registered: registration.event.registered_count,
            capacity: registration.event.capacity,
          })}
        </Alert>
      ) : null}

      {canApproveWithPriorityOverride ? (
        <Alert
          tone="warning"
          title={t('admin.registrations.detail.aheadAlertTitle')}
          action={
            <Button
              size="sm"
              variant="outline"
              disabled={submitting !== null}
              onClick={() => openPriorityModal()}
            >
              {t('admin.registrations.detail.overridePriorityBtn')}
            </Button>
          }
        >
          {t('admin.registrations.detail.aheadAlertRank')}{' '}
          <strong>#{registration.priority_rank ?? '—'}</strong>
          {(registration.ahead_count ?? 0) > 0
            ? t('admin.registrations.detail.aheadAlertCount', {
                ahead: registration.ahead_count ?? 0,
              })
            : ''}
          {t('admin.registrations.detail.aheadAlertTail')}
        </Alert>
      ) : null}

      <div className="grid-2">
        <Card>
          <h2 className="card-subtitle">{t('admin.registrations.detail.applicantBoxTitle')}</h2>
          <div className="flex flex-col gap-2 text-sm">
            <div className="flex items-center gap-2 flex-wrap">
              <UserIcon size={15} />
              <span className="font-medium">{registration.applicant.name}</span>
              <Badge tone={registration.applicant.status === 'active' ? 'ink' : 'destructive'}>
                {registration.applicant.status === 'active'
                  ? t('admin.registrations.detail.applicantActive')
                  : t('admin.registrations.detail.applicantSuspended')}
              </Badge>
            </div>
            <div className="flex items-center gap-2 text-muted">
              <Mail size={15} />
              <span>{registration.applicant.email}</span>
            </div>
            <div>
              <ApplicantAttendanceBadge
                applicantId={registration.applicant.id}
                attendance={registration.applicant_attendance}
              />
            </div>
          </div>
        </Card>

        <Card>
          <h2 className="card-subtitle">{t('admin.registrations.detail.capacityBoxTitle')}</h2>
          <div className="flex flex-col gap-2 text-sm">
            <div className="flex items-center gap-2 text-muted">
              <Calendar size={15} />
              <span>
                {t('admin.registrations.detail.startsAtLine', {
                  time: formatEventDateTime(registration.event.starts_at, locale),
                })}
              </span>
            </div>
            <div className="tabular-nums">
              <strong>{t('admin.registrations.detail.confirmedLabel')}</strong>{' '}
              {registration.event.registered_count} / {registration.event.capacity} ·{' '}
              <strong>{t('admin.registrations.detail.remainingLabel')}</strong>{' '}
              {registration.event.seats_remaining}
            </div>
            {(registration.event.extra_registered_count ?? 0) > 0 ||
            (registration.event.active_allocated_extra_count ?? 0) > 0 ? (
              <div className="text-xs text-muted tabular-nums">
                {t('admin.registrations.detail.extraCountsLine', {
                  extraReg: registration.event.extra_registered_count ?? 0,
                  extraAlloc: registration.event.active_allocated_extra_count ?? 0,
                })}
              </div>
            ) : null}
            {registration.event.open_general_review_slots !== undefined ? (
              <div className="text-xs text-muted tabular-nums">
                {t('admin.registrations.detail.openReviewSlotsLine', {
                  pending: registration.event.eligible_general_pending_count ?? 0,
                  open: registration.event.open_general_review_slots,
                })}
              </div>
            ) : null}
          </div>
        </Card>
      </div>

      {(registration.extra_slot || registration.status === 'pending') ? (
        <Card>
          <div className="flex items-start justify-between gap-4 flex-wrap">
            <div className="flex flex-col gap-2">
              <h2 className="card-subtitle mb-0">
                {t('admin.registrations.detail.extraSlotBoxTitle')}
              </h2>
              {registration.extra_slot ? (
                <div className="flex flex-col gap-1 text-sm">
                  <div className="flex items-center gap-2 flex-wrap">
                    <Badge tone={extraSlotStatusBadgeTone(extraSlotEffectiveStatus ?? '')}>
                      {extraSlotStatusLabel(extraSlotEffectiveStatus ?? '', locale)}
                    </Badge>
                    <span className="text-xs text-muted tabular-nums">
                      {t('admin.registrations.detail.extraGrantedAt', {
                        time: formatEventDateTime(registration.extra_slot.granted_at, locale),
                      })}
                    </span>
                  </div>
                  <div className="text-xs text-secondary pre-wrap-break mt-1">
                    <strong>{t('admin.registrations.detail.extraGrantReason')}</strong>{' '}
                    {registration.extra_slot.grant_reason}
                  </div>
                  {hasActiveAllocatedExtraSlot && registration.status === 'pending' ? (
                    <div className="text-xs text-subtle mt-1">
                      {getExtraSlotPendingNotice(locale)}
                    </div>
                  ) : registration.extra_slot.status === 'allocated' && isPastOrInactiveEvent ? (
                    <div className="text-xs text-subtle mt-1">
                      {t('admin.registrations.detail.extraExpiredNote')}
                    </div>
                  ) : null}
                </div>
              ) : (
                <p className="text-xs text-muted m-0">
                  {t('admin.registrations.detail.extraGeneralHint')}
                </p>
              )}
            </div>

            <div className="flex flex-col items-end gap-1">
              {registration.extra_slot &&
              (registration.extra_slot.status === 'allocated' ||
                extraSlotEffectiveStatus === 'allocated') ? (
                <>
                  <Button
                    size="sm"
                    variant="destructive-outline"
                    disabled={!canRevokeExtraSlot || submitting !== null}
                    onClick={() => {
                      setRevokeReason('');
                      setRevokeError(null);
                      setRevokeModalOpen(true);
                    }}
                  >
                    <RotateCcw size={14} aria-hidden="true" />
                    {t('admin.registrations.detail.revokeExtraBtn')}
                  </Button>
                  {isOwnApplication ? (
                    <span className="text-xs text-subtle">
                      {t('admin.registrations.detail.revokeOwnNote')}
                    </span>
                  ) : isPastOrInactiveEvent ? (
                    <span className="text-xs text-subtle">
                      {t('admin.registrations.detail.revokeExpiredNote')}
                    </span>
                  ) : null}
                </>
              ) : registration.status === 'pending' ? (
                <>
                  <Button
                    size="sm"
                    variant="secondary"
                    disabled={!canGrantExtraSlot || submitting !== null}
                    onClick={() => {
                      setGrantReason('');
                      setGrantError(null);
                      setGrantModalOpen(true);
                    }}
                  >
                    <PlusCircle size={14} aria-hidden="true" />
                    {t('admin.registrations.detail.grantExtraBtn')}
                  </Button>
                  {isPastOrInactiveEvent ? (
                    <span className="text-xs text-subtle">
                      {t('admin.registrations.detail.grantExpiredNote')}
                    </span>
                  ) : isOwnApplication ? (
                    <span className="text-xs text-subtle">
                      {t('admin.registrations.detail.grantOwnNote')}
                    </span>
                  ) : null}
                </>
              ) : null}
            </div>
          </div>
        </Card>
      ) : null}

      <Card>
        <h2 className="card-subtitle">
          {t('admin.registrations.detail.reasonAndProvenanceTitle')}
        </h2>
        {registration.application ? (
          <p className="m-0 pre-wrap-break leading-relaxed">
            {registration.application.reason}
          </p>
        ) : (
          <p className="text-muted m-0">{t('admin.registrations.detail.legacyDirectNote')}</p>
        )}
        {registration.application?.source_type === 'speaker_fallback' ? (
          <p className="text-sm mt-3 mb-0">
            <strong>{t('admin.registrations.detail.sourceFallbackPrefix')}</strong>{' '}
            {t('admin.registrations.detail.sourceFallbackText')}
            {registration.application.source_speaker_submission_id ? (
              <>
                {' '}
                (
                <Link
                  to={`/admin/submissions/${registration.application.source_speaker_submission_id}`}
                  className="link-underline"
                >
                  {t('admin.registrations.detail.viewSubmissionLink')}
                </Link>
                )
              </>
            ) : null}
            .
          </p>
        ) : null}
        {registration.application?.waitlisted_at ? (
          <div className="text-sm mt-3 flex flex-col gap-1">
            <div>
              <strong>{t('admin.registrations.detail.waitlistedLabel')}</strong>{' '}
              {formatEventDateTime(registration.application.waitlisted_at, locale)}
              {registration.application.original_waitlist_position
                ? t('admin.registrations.detail.waitlistPosSuffix', {
                    pos: registration.application.original_waitlist_position,
                  })
                : ''}
            </div>
            {registration.application.promoted_at ? (
              <div>
                <strong>{t('admin.registrations.detail.promotedLabel')}</strong>{' '}
                {formatEventDateTime(registration.application.promoted_at, locale)} ·{' '}
                {promoModeText ? `${promoModeText} · ` : ''}
                {registration.application.promoted_by
                  ? t('admin.registrations.detail.promotedBy', {
                      name: registration.application.promoted_by.name,
                    })
                  : t('admin.registrations.detail.promotedAutoFifo')}
              </div>
            ) : null}
            {registration.application.promotion_override_reason ? (
              <div>
                <strong>{t('admin.registrations.detail.overrideReasonField')}</strong>{' '}
                {registration.application.promotion_override_reason}
              </div>
            ) : null}
            {registration.status === 'pending' ? (
              <Alert tone="info">{t('admin.registrations.detail.pendingWaitlistAlert')}</Alert>
            ) : null}
          </div>
        ) : null}
        {registration.application?.approval_priority_overridden ? (
          <div className="text-sm mt-3 note-box">
            <div>
              <strong>{t('admin.registrations.detail.priorityAuditTitle')}</strong>{' '}
              {t('admin.registrations.detail.priorityAuditRank', {
                rank: registration.application.approval_priority_rank_at_decision ?? '—',
              })}
            </div>
            {registration.application.approval_override_reason ? (
              <div className="mt-1">
                <strong>{t('admin.registrations.detail.priorityAuditReason')}</strong>{' '}
                {registration.application.approval_override_reason}
              </div>
            ) : null}
          </div>
        ) : null}
      </Card>

      {registration.status !== 'pending' ? (
        <Card>
          <h2 className="card-subtitle">{t('admin.registrations.detail.resultCardTitle')}</h2>
          <div className="flex flex-col gap-2 text-sm">
            <div>
              <strong>{t('admin.registrations.detail.currentStatusLabel')}</strong>{' '}
              {registrationStatusLabel(effectiveStatus, registration.status, locale)}
            </div>
            {confirmedSourceText ? (
              <div>
                <strong>{t('admin.registrations.detail.ledgerLabel')}</strong>{' '}
                {confirmedSourceText}
              </div>
            ) : null}
            {registration.application?.reviewed_by ? (
              <div>
                <strong>{t('admin.registrations.detail.reviewerLabel')}</strong>{' '}
                {registration.application.reviewed_by.name}
              </div>
            ) : null}
            {registration.application?.reviewed_at ? (
              <div>
                <strong>{t('admin.registrations.detail.reviewTimeLabel')}</strong>{' '}
                {formatEventDateTime(registration.application.reviewed_at, locale)}
              </div>
            ) : null}
            {registration.application?.review_note ? (
              <div className="mt-2">
                <strong>{t('admin.registrations.detail.reviewNoteLabel')}</strong>
                <p className="text-muted mt-1 m-0 pre-wrap-break">
                  {registration.application.review_note}
                </p>
              </div>
            ) : (
              <div className="text-muted">{t('admin.registrations.detail.noReviewNote')}</div>
            )}
          </div>
        </Card>
      ) : canReviewPendingPublished ? (
        <div className="grid-2">
          <Card>
            <div className="flex items-center gap-2 mb-3">
              <CheckCircle2 size={18} />
              <h2 className="card-subtitle-inline">
                {t('admin.registrations.detail.approveCardTitle')}
              </h2>
            </div>
            <p className="text-xs text-muted mb-3">
              {hasActiveAllocatedExtraSlot
                ? t('admin.registrations.detail.approveExtraHint')
                : t('admin.registrations.detail.approveGeneralHint', {
                    remaining: registration.event.seats_remaining,
                  })}
            </p>
            <div className="flex flex-col gap-3">
              <TextareaField
                id="approve-review-note"
                label={t('admin.registrations.detail.approveNoteLabel')}
                rows={4}
                placeholder={t('admin.registrations.detail.approveNotePlaceholder')}
                value={approveNote}
                disabled={
                  (!registration.review.can_approve && !canApproveWithPriorityOverride) ||
                  isPastOrInactiveEvent ||
                  submitting !== null
                }
                error={approveNoteError ?? undefined}
                hint={t('admin.registrations.detail.charsLimitHint', {
                  max: REVIEW_NOTE_MAX,
                  count: approveCharCount,
                })}
                onChange={(e) => {
                  setApproveNote(e.target.value);
                  if (approveNoteError) setApproveNoteError(null);
                }}
              />
              {!registration.review.can_approve && blockedLabel ? (
                <p className="text-xs text-muted m-0">{blockedLabel}</p>
              ) : null}
              <div className="flex items-center gap-2 flex-wrap">
                <Button
                  variant="primary"
                  disabled={
                    !registration.review.can_approve ||
                    isPastOrInactiveEvent ||
                    submitting !== null
                  }
                  loading={submitting === 'approve' && !priorityModalOpen}
                  onClick={handleApprove}
                >
                  {t('admin.registrations.detail.approveSubmitBtn')}
                </Button>
                {canApproveWithPriorityOverride ? (
                  <Button
                    variant="outline"
                    disabled={submitting !== null}
                    onClick={() => openPriorityModal()}
                  >
                    {t('admin.registrations.detail.overridePriorityBtn')}
                  </Button>
                ) : null}
              </div>
            </div>
          </Card>

          <Card>
            <div className="flex items-center gap-2 mb-3">
              <XCircle size={18} />
              <h2 className="card-subtitle-inline">
                {t('admin.registrations.detail.rejectCardTitle')}
              </h2>
            </div>
            <p className="text-xs text-muted mb-3">
              {t('admin.registrations.detail.rejectCardDesc')}
            </p>
            <div className="flex flex-col gap-3">
              <TextareaField
                id="reject-review-note"
                label={t('admin.registrations.detail.rejectNoteLabel')}
                required
                rows={4}
                placeholder={t('admin.registrations.detail.rejectNotePlaceholder')}
                value={rejectNote}
                disabled={!registration.review.can_reject || submitting !== null}
                error={rejectNoteError ?? undefined}
                hint={t('admin.registrations.detail.charsRequiredHint', {
                  max: REVIEW_NOTE_MAX,
                  count: rejectCharCount,
                })}
                onChange={(e) => {
                  setRejectNote(e.target.value);
                  if (rejectNoteError) setRejectNoteError(null);
                }}
              />
              <Button
                variant="destructive"
                disabled={!registration.review.can_reject || submitting !== null}
                loading={submitting === 'reject'}
                onClick={handleReject}
              >
                {t('admin.registrations.detail.rejectSubmitBtn')}
              </Button>
            </div>
          </Card>
        </div>
      ) : null}

      <Modal
        open={priorityModalOpen}
        title={t('admin.registrations.detail.overrideModalTitle')}
        onClose={() => submitting === null && setPriorityModalOpen(false)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setPriorityModalOpen(false)}
              disabled={submitting !== null}
            >
              {t('common.cancel')}
            </Button>
            <Button
              type="submit"
              form="detail-priority-override-form"
              loading={submitting === 'approve'}
            >
              {t('admin.registrations.detail.overrideConfirmBtn')}
            </Button>
          </>
        }
      >
        <form
          id="detail-priority-override-form"
          className="form-stack"
          onSubmit={handlePriorityOverrideSubmit}
          noValidate
        >
          {overrideModalError ? <Alert tone="destructive">{overrideModalError}</Alert> : null}
          <Alert tone="warning">
            {t('admin.registrations.detail.overrideModalBefore')}{' '}
            <strong>{registration.applicant.name}</strong>
            {overrideRankHint.rank
              ? t('admin.registrations.detail.overrideModalRank', { rank: overrideRankHint.rank })
              : ''}
            {overrideRankHint.ahead
              ? t('admin.registrations.detail.overrideModalAhead', {
                  ahead: overrideRankHint.ahead,
                })
              : ''}
            {t('admin.registrations.detail.overrideModalAfter')}
          </Alert>
          <TextareaField
            id="detail-priority-override-reason"
            label={t('admin.registrations.detail.fifoOverrideLabel')}
            required
            rows={3}
            placeholder={t('admin.registrations.detail.overridePlaceholder')}
            value={overrideReason}
            onChange={(e) => {
              setOverrideReason(e.target.value);
              if (overrideReasonError) setOverrideReasonError(null);
            }}
            error={overrideReasonError ?? undefined}
            hint={t('admin.registrations.detail.hint500')}
          />
        </form>
      </Modal>

      <Modal
        open={grantModalOpen}
        title={t('admin.registrations.detail.extraSlotBoxTitle')}
        onClose={() => !grantSubmitting && setGrantModalOpen(false)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setGrantModalOpen(false)}
              disabled={grantSubmitting}
            >
              {t('common.cancel')}
            </Button>
            <Button
              type="submit"
              form="detail-grant-extra-form"
              loading={grantSubmitting}
            >
              {t('admin.registrations.queue.grantConfirmBtn')}
            </Button>
          </>
        }
      >
        <form
          id="detail-grant-extra-form"
          className="form-stack"
          onSubmit={handleGrantExtraSubmit}
          noValidate
        >
          <Alert tone="info">{getExtraSlotPendingNotice(locale)}</Alert>
          <TextareaField
            id="detail-grant-extra-reason"
            label={t('admin.registrations.queue.grantReasonLabel')}
            required
            rows={3}
            placeholder={t('admin.registrations.detail.grantPlaceholder')}
            value={grantReason}
            onChange={(e) => {
              setGrantReason(e.target.value);
              if (grantError) setGrantError(null);
            }}
            error={grantError ?? undefined}
            hint={t('admin.registrations.detail.grantHintInternal')}
          />
        </form>
      </Modal>

      <Modal
        open={revokeModalOpen}
        title={t('admin.registrations.detail.revokeModalTitle')}
        onClose={() => !revokeSubmitting && setRevokeModalOpen(false)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setRevokeModalOpen(false)}
              disabled={revokeSubmitting}
            >
              {t('common.cancel')}
            </Button>
            <Button
              type="submit"
              form="detail-revoke-extra-form"
              variant="destructive"
              loading={revokeSubmitting}
            >
              {t('admin.registrations.detail.revokeConfirmBtn')}
            </Button>
          </>
        }
      >
        <form
          id="detail-revoke-extra-form"
          className="form-stack"
          onSubmit={handleRevokeExtraSubmit}
          noValidate
        >
          <Alert tone="warning">
            {t('admin.registrations.detail.revokeModalBefore')}{' '}
            <strong>{registration.applicant.name}</strong>{' '}
            {t('admin.registrations.detail.revokeModalAfter')}
          </Alert>
          <TextareaField
            id="detail-revoke-extra-reason"
            label={t('admin.registrations.detail.revokeReasonLabel')}
            required
            rows={3}
            placeholder={t('admin.registrations.detail.revokePlaceholder')}
            value={revokeReason}
            onChange={(e) => {
              setRevokeReason(e.target.value);
              if (revokeError) setRevokeError(null);
            }}
            error={revokeError ?? undefined}
            hint={t('admin.registrations.detail.hint500')}
          />
        </form>
      </Modal>
    </div>
  );
}

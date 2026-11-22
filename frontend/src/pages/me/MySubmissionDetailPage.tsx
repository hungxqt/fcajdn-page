import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { Calendar, Clock, Edit3, MapPin, Send, Share2, Ticket } from 'lucide-react';
import { useI18n } from '../../i18n/I18nContext';
import { Badge, Card } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { Modal } from '../../components/ui/Modal';
import { SafeMarkdown } from '../../components/ui/SafeMarkdown';
import { LoadingState } from '../../components/ui/Feedback';
import { SubmissionForm } from '../../components/submissions/SubmissionForm';
import { SlideUploader } from '../../components/submissions/SlideUploader';
import { SpeakerFeedbackSummaryCard } from '../../components/feedback/SpeakerFeedbackSummaryCard';
import { FallbackStatus } from '../../components/submissions/FallbackStatus';
import { apiFetch, resubmitMySpeakerSubmission } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import {
  computeEffectiveSubmissionStatus,
  formatDateRange,
  formatEventDateTime,
  submissionStatusBadgeTone,
  submissionStatusLabel,
} from '../../lib/format';
import { updateMySubmissionSlideSharing } from '../../lib/submissionFilesApi';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { EventView, SpeakerSubmissionView, SubmissionPayload } from '../../types/api';

export function MySubmissionDetailPage() {
  const { submissionId } = useParams<{ submissionId: string }>();
  const { t } = useI18n();

  const [submission, setSubmission] = useState<SpeakerSubmissionView | null>(null);
  const [eventInfo, setEventInfo] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  useDocumentTitle(
    submission
      ? t('routes.mySubmissionWithTopic', { topic: submission.topic_title })
      : t('routes.mySubmissionFallback'),
  );

  const [editing, setEditing] = useState(false);
  const [savingEdit, setSavingEdit] = useState(false);
  const [editError, setEditError] = useState<string | null>(null);
  const [editFieldErrors, setEditFieldErrors] = useState<Record<string, string>>({});
  const [actionMsg, setActionMsg] = useState<string | null>(null);

  const [togglingShare, setTogglingShare] = useState(false);
  const togglingShareRef = useRef(false);
  const [shareError, setShareError] = useState<string | null>(null);

  const [withdrawOpen, setWithdrawOpen] = useState(false);
  const [withdrawing, setWithdrawing] = useState(false);
  const [resubmitting, setResubmitting] = useState(false);
  const [nowMs, setNowMs] = useState(() => Date.now());

  const loadSubmission = useCallback(async () => {
    if (!submissionId) return;
    await Promise.resolve();
    setLoading(true);
    setLoadError(null);
    try {
      const sub = await apiFetch<SpeakerSubmissionView>(
        `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}`,
      );
      setSubmission(sub);
      setNowMs(Date.now());
      // Fetch event details best-effort to show speaker_materials_closes_at.
      apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(sub.event.id)}`)
        .then((ev) => {
          setEventInfo(ev);
          setNowMs(Date.now());
        })
        .catch(() => undefined);
    } catch (err) {
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      setLoading(false);
    }
  }, [submissionId]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadSubmission();
    });
    return () => {
      active = false;
    };
  }, [loadSubmission]);

  const handleSaveEdit = async (payload: SubmissionPayload) => {
    if (!submissionId) return;
    setSavingEdit(true);
    setEditError(null);
    setEditFieldErrors({});
    setActionMsg(null);
    try {
      const updated = await apiFetch<SpeakerSubmissionView>(
        `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}`,
        {
          method: 'PATCH',
          body: payload,
        },
      );
      setSubmission(updated);
      setEditing(false);
      setActionMsg(t('me.submissions.detail.editSavedMsg'));
    } catch (err) {
      setEditFieldErrors(extractFieldErrors(err));
      setEditError(getFriendlyErrorMessage(err));
    } finally {
      setSavingEdit(false);
    }
  };

  const handleToggleSlideSharing = async () => {
    if (!submission || togglingShareRef.current) return;
    togglingShareRef.current = true;
    setTogglingShare(true);
    setShareError(null);
    setActionMsg(null);
    const nextValue = !submission.speaker_share_slides;
    try {
      const updated = await updateMySubmissionSlideSharing(submission.id, nextValue);
      setSubmission(updated);
      setActionMsg(
        nextValue
          ? t('me.submissions.detail.shareEnabledMsg')
          : t('me.submissions.detail.shareDisabledMsg'),
      );
    } catch (err) {
      setShareError(getFriendlyErrorMessage(err));
    } finally {
      togglingShareRef.current = false;
      setTogglingShare(false);
    }
  };

  const handleResubmit = async () => {
    if (!submissionId || resubmitting) return;
    setResubmitting(true);
    setEditError(null);
    setActionMsg(null);
    try {
      const updated = await resubmitMySpeakerSubmission(submissionId);
      setSubmission(updated);
      setNowMs(Date.now());
      setEditing(false);
      setActionMsg(t('me.submissions.detail.resubmittedMsg'));
    } catch (err) {
      setEditError(getFriendlyErrorMessage(err));
    } finally {
      setResubmitting(false);
    }
  };

  const handleWithdraw = async () => {
    if (!submissionId) return;
    setWithdrawing(true);
    setEditError(null);
    setActionMsg(null);
    try {
      const updated = await apiFetch<SpeakerSubmissionView>(
        `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}/withdraw`,
        { method: 'POST' },
      );
      setSubmission(updated);
      setWithdrawOpen(false);
      setEditing(false);
      setActionMsg(t('me.submissions.detail.withdrawnMsg'));
    } catch (err) {
      setWithdrawOpen(false);
      setEditError(getFriendlyErrorMessage(err));
    } finally {
      setWithdrawing(false);
    }
  };

  if (loading && !submission) {
    return <LoadingState label={t('me.submissions.detail.loading')} />;
  }

  if (loadError || !submission) {
    return (
      <Card>
        <Alert tone="destructive">{loadError || t('me.submissions.detail.notFoundFallback')}</Alert>
        <div className="mt-4">
          <Link to="/me/participations?tab=submissions" className="btn btn-primary">
            {t('me.submissions.detail.backToMyParticipationsBtn')}
          </Link>
        </div>
      </Card>
    );
  }

  const effective = computeEffectiveSubmissionStatus(
    submission.status,
    submission.event.status,
    submission.effective_status,
  );
  const isEventPublished = submission.event.status === 'published';
  const canEdit =
    submission.can_edit &&
    (submission.status === 'pending' || submission.status === 'revision_requested') &&
    isEventPublished;
  const canResubmit =
    submission.status === 'revision_requested' && submission.can_edit && isEventPublished;
  const canWithdraw =
    (submission.status === 'pending' ||
      submission.status === 'revision_requested' ||
      submission.status === 'approved') &&
    isEventPublished;
  const canManageFiles =
    submission.can_manage_files &&
    (submission.status === 'pending' ||
      submission.status === 'revision_requested' ||
      submission.status === 'approved') &&
    isEventPublished;
  const canToggleSlideSharing =
    (submission.status === 'pending' ||
      submission.status === 'revision_requested' ||
      submission.status === 'approved') &&
    (submission.event.status === 'published' || submission.event.status === 'completed');
  const canViewTicket =
    Boolean(submission.participation_id) &&
    (submission.status === 'approved' ||
      submission.status === 'revoked' ||
      (submission.status === 'withdrawn' && Boolean(submission.reviewed_at)));

  const speakerOptIn = Boolean(submission.speaker_share_slides);
  const adminSlideApproved = Boolean(submission.admin_share_slides_approved);
  const slidesSharedPublicly =
    submission.slides_shared_publicly ??
    (submission.status === 'approved' &&
      Boolean(submission.file && submission.file.status === 'active') &&
      speakerOptIn &&
      adminSlideApproved);

  const hasScheduledSlot = Boolean(submission.session_starts_at && submission.session_ends_at);
  const resolvedEventEndsAt = submission.event.ends_at ?? eventInfo?.ends_at ?? null;
  const hasEventEnded =
    submission.event.status === 'completed' ||
    (Boolean(resolvedEventEndsAt) && nowMs >= new Date(resolvedEventEndsAt!).getTime());
  const canViewFeedbackSummary =
    submission.status === 'approved' &&
    submission.event.status !== 'cancelled' &&
    hasEventEnded;

  return (
    <div className="page-narrow-860 flex flex-col gap-5">
      <div className="flex items-center justify-between gap-3 flex-wrap">
        <Link
          to="/me/participations?tab=submissions"
          className="text-sm text-subtle link-underline"
        >
          {t('me.submissions.detail.backLink')}
        </Link>
        <Link to={`/events/${submission.event.id}`} className="btn btn-secondary btn-sm">
          {t('me.submissions.detail.viewEventPageBtn')}
        </Link>
      </div>

      {actionMsg ? <Alert tone="success">{actionMsg}</Alert> : null}
      {editError && !editing ? <Alert tone="destructive">{editError}</Alert> : null}

      {effective === 'event_completed' ? (
        <Alert
          tone="info"
          title={
            submission.status === 'pending' || submission.status === 'revision_requested'
              ? t('me.submissions.detail.completedPendingTitle')
              : t('me.submissions.detail.completedTitle')
          }
        >
          {submission.status === 'pending' || submission.status === 'revision_requested'
            ? t('me.submissions.detail.completedPendingBody')
            : t('me.submissions.detail.completedBody')}
        </Alert>
      ) : effective === 'event_cancelled' ? (
        <Alert tone="warning" title={t('me.submissions.detail.cancelledTitle')}>
          {t('me.submissions.detail.cancelledBody')}
        </Alert>
      ) : null}

      <Card>
        <div className="flex items-start justify-between gap-4 flex-wrap">
          <div>
            <div className="flex items-center gap-2 flex-wrap">
              <Badge tone={submissionStatusBadgeTone(effective)}>
                {submissionStatusLabel(effective)}
              </Badge>
              {submission.estimated_duration_minutes ? (
                <Badge tone="outline" className="tabular-nums">
                  <Clock size={12} aria-hidden="true" />
                  {t('me.submissions.detail.durationMinutes', {
                    minutes: submission.estimated_duration_minutes,
                  })}
                </Badge>
              ) : null}
            </div>
            <h1 className="page-title mt-3">{submission.topic_title}</h1>
            <p className="page-subtitle">
              {t('me.submissions.detail.eventPrefix')}{' '}
              <strong>{submission.event.title}</strong> · {t('me.submissions.detail.startsPrefix')}{' '}
              {formatEventDateTime(submission.event.starts_at)}
            </p>

            {hasScheduledSlot || submission.session_room ? (
              <div className="flex items-center gap-2 flex-wrap mt-3">
                {hasScheduledSlot ? (
                  <Badge tone="neutral" className="tabular-nums">
                    <Calendar size={12} aria-hidden="true" />
                    {t('me.submissions.detail.sessionSlotPrefix')}{' '}
                    {formatDateRange(submission.session_starts_at!, submission.session_ends_at!)}
                  </Badge>
                ) : null}
                {submission.session_room ? (
                  <Badge tone="outline">
                    <MapPin size={12} aria-hidden="true" />
                    {submission.session_room}
                  </Badge>
                ) : null}
              </div>
            ) : submission.status === 'approved' ? (
              <div className="mt-3">
                <Badge tone="outline">{t('me.submissions.detail.unscheduledSlotBadge')}</Badge>
              </div>
            ) : null}
          </div>

          <div className="flex items-center gap-2 flex-wrap">
            {canViewTicket ? (
              <Link
                to={`/me/participations/${encodeURIComponent(submission.participation_id)}/ticket`}
                className="btn btn-primary btn-sm"
              >
                <Ticket size={14} aria-hidden="true" />
                {t('me.submissions.detail.viewTicketBtn')}
              </Link>
            ) : null}
            {canEdit && !editing ? (
              <Button variant="outline" size="sm" onClick={() => setEditing(true)}>
                <Edit3 size={14} />
                {t('me.submissions.detail.editBtn')}
              </Button>
            ) : null}
            {canResubmit && !editing ? (
              <Button
                variant="primary"
                size="sm"
                loading={resubmitting}
                disabled={resubmitting}
                onClick={handleResubmit}
              >
                <Send size={14} aria-hidden="true" />
                {t('me.submissions.detail.resubmitBtn')}
              </Button>
            ) : null}
            {canWithdraw ? (
              <Button
                variant="destructive-outline"
                size="sm"
                onClick={() => setWithdrawOpen(true)}
              >
                {t('me.submissions.detail.withdrawBtn')}
              </Button>
            ) : null}
          </div>
        </div>

        {submission.status === 'revision_requested' && effective === 'revision_requested' ? (
          <Alert tone="warning" title={t('me.submissions.detail.revisionTitle')} className="mt-4">
            <div>
              {submission.review_note || t('me.submissions.detail.revisionFallbackNote')}
            </div>
            {submission.reviewed_at ? (
              <div className="text-xs text-subtle mt-1">
                {t('me.submissions.detail.revisionRequestedAt', {
                  time: formatEventDateTime(submission.reviewed_at),
                })}
              </div>
            ) : null}
          </Alert>
        ) : submission.status === 'revoked' ? (
          <Alert tone="destructive" title={t('me.submissions.detail.revokedTitle')} className="mt-4">
            <div>
              {submission.review_note || t('me.submissions.detail.revokedFallbackNote')}
            </div>
            <div className="text-xs mt-1">
              {t('me.submissions.detail.revokedSubNote')}
            </div>
            {submission.reviewed_at ? (
              <div className="text-xs text-subtle mt-1">
                {t('me.submissions.detail.revokedAt', {
                  time: formatEventDateTime(submission.reviewed_at),
                })}
              </div>
            ) : null}
          </Alert>
        ) : submission.review_note ? (
          <Alert
            tone={submission.status === 'rejected' ? 'destructive' : 'info'}
            title={
              submission.status === 'rejected'
                ? t('me.submissions.detail.rejectedTitle')
                : t('me.submissions.detail.reviewFeedbackTitle')
            }
            className="mt-4"
          >
            {submission.review_note}
            {submission.reviewed_at ? (
              <div className="text-xs text-subtle mt-1">
                {t('me.submissions.detail.reviewedAt', {
                  time: formatEventDateTime(submission.reviewed_at),
                })}
              </div>
            ) : null}
          </Alert>
        ) : null}

        {!editing ? (
          <FallbackStatus fallback={submission.attendee_fallback} audience="owner" />
        ) : null}

        {canEdit && editing ? (
          <div className="mt-6">
            <SubmissionForm
              initialValues={{
                topic_title: submission.topic_title,
                topic_description: submission.topic_description ?? '',
                speaker_bio: submission.speaker_bio ?? '',
                tagsRaw: submission.tags.join(', '),
                estimated_duration_minutes:
                  submission.estimated_duration_minutes !== null
                    ? String(submission.estimated_duration_minutes)
                    : '',
                notes_to_admin: submission.notes_to_admin ?? '',
                speaker_share_slides: speakerOptIn,
              }}
              submitLabel={t('me.submissions.detail.saveEditLabel')}
              fallback={{
                alreadyRequested: submission.attendee_fallback?.intent_status === 'requested',
                initialReason: submission.attendee_fallback?.reason ?? '',
              }}
              submitting={savingEdit}
              formError={editError}
              fieldErrors={editFieldErrors}
              onSubmit={handleSaveEdit}
              onCancel={() => {
                setEditing(false);
                setEditError(null);
              }}
            />
          </div>
        ) : (
          <div className="flex flex-col gap-4 mt-5">
            <div>
              <div className="text-xs font-semibold text-subtle uppercase">
                {t('me.submissions.detail.descHeading')}
              </div>
              {submission.topic_description ? (
                <SafeMarkdown content={submission.topic_description} className="mt-1" />
              ) : (
                <p className="mt-1 text-muted m-0">{t('me.submissions.detail.noDesc')}</p>
              )}
            </div>

            <div>
              <div className="text-xs font-semibold text-subtle uppercase">
                {t('me.submissions.detail.bioHeading')}
              </div>
              <p className="mt-1 pre-line m-0">
                {submission.speaker_bio || t('me.submissions.detail.noBio')}
              </p>
            </div>

            {submission.tags.length > 0 ? (
              <div>
                <div className="text-xs font-semibold text-subtle uppercase">
                  {t('me.submissions.detail.tagsHeading')}
                </div>
                <div className="tag-list mt-2">
                  {submission.tags.map((tag) => (
                    <Badge key={tag} tone="outline">
                      #{tag}
                    </Badge>
                  ))}
                </div>
              </div>
            ) : null}

            {submission.notes_to_admin ? (
              <div>
                <div className="text-xs font-semibold text-subtle uppercase">
                  {t('me.submissions.detail.notesHeading')}
                </div>
                <p className="mt-1 text-muted pre-line m-0">
                  {submission.notes_to_admin}
                </p>
              </div>
            ) : null}

            <div className="text-xs text-subtle tabular-nums">
              {t('me.submissions.detail.submittedAndUpdated', {
                submitted: formatEventDateTime(submission.submitted_at),
                updated: formatEventDateTime(submission.updated_at),
              })}
            </div>
          </div>
        )}
      </Card>

      <Card>
        <div className="flex items-start justify-between gap-3 flex-wrap">
          <div>
            <h2 className="section-title mb-1">{t('me.submissions.detail.sharingSectionTitle')}</h2>
            <p className="text-sm text-subtle m-0">
              {t('me.submissions.detail.sharingSectionDesc')}
            </p>
          </div>
          {slidesSharedPublicly ? (
            <Badge tone="ink">{t('me.submissions.detail.sharingReadyBadge')}</Badge>
          ) : (
            <Badge tone="outline">{t('me.submissions.detail.sharingPrivateBadge')}</Badge>
          )}
        </div>

        {shareError ? (
          <Alert tone="destructive" className="mt-3">
            {shareError}
          </Alert>
        ) : null}

        <div className="slide-gates-grid mt-4">
          <div className="slide-gate-box">
            <span className="text-xs font-semibold text-subtle uppercase">
              {t('me.submissions.detail.gateSpeakerTitle')}
            </span>
            <div>
              <Badge tone={speakerOptIn ? 'ink' : 'neutral'}>
                {speakerOptIn
                  ? t('me.submissions.detail.gateSpeakerOn')
                  : t('me.submissions.detail.gateSpeakerOff')}
              </Badge>
            </div>
          </div>

          <div className="slide-gate-box">
            <span className="text-xs font-semibold text-subtle uppercase">
              {t('me.submissions.detail.gateAdminTitle')}
            </span>
            <div>
              <Badge tone={adminSlideApproved ? 'ink' : 'outline'}>
                {adminSlideApproved
                  ? t('me.submissions.detail.gateAdminApproved')
                  : submission.file
                    ? t('me.submissions.detail.gateAdminPending')
                    : t('me.submissions.detail.gateAdminNoFile')}
              </Badge>
            </div>
          </div>
        </div>

        <p className="text-xs text-subtle mt-3 m-0">
          {t('me.submissions.detail.sharingResetNote')}
        </p>

        {canToggleSlideSharing ? (
          <div className="mt-4">
            <Button
              variant={speakerOptIn ? 'outline' : 'primary'}
              size="sm"
              loading={togglingShare}
              onClick={handleToggleSlideSharing}
            >
              <Share2 size={14} aria-hidden="true" />
              {speakerOptIn
                ? t('me.submissions.detail.disableShareBtn')
                : t('me.submissions.detail.enableShareBtn')}
            </Button>
          </div>
        ) : null}
      </Card>

      {canViewFeedbackSummary ? (
        <SpeakerFeedbackSummaryCard submissionId={submission.id} />
      ) : null}

      <SlideUploader
        key={submission.id}
        submissionId={submission.id}
        activeFile={submission.file}
        canManageFiles={canManageFiles}
        eventStatus={submission.event.status}
        submissionStatus={submission.status}
        materialsClosesAt={eventInfo?.speaker_materials_closes_at}
        onChanged={loadSubmission}
      />

      <Modal
        open={withdrawOpen}
        title={t('me.submissions.detail.withdrawModalTitle')}
        onClose={() => !withdrawing && setWithdrawOpen(false)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setWithdrawOpen(false)}
              disabled={withdrawing}
            >
              {t('me.submissions.detail.keepSubmissionBtn')}
            </Button>
            <Button variant="destructive" loading={withdrawing} onClick={handleWithdraw}>
              {t('me.submissions.detail.confirmWithdrawBtn')}
            </Button>
          </>
        }
      >
        <p className="text-muted m-0">
          {t('me.submissions.detail.withdrawModalBody')}
        </p>
      </Modal>
    </div>
  );
}

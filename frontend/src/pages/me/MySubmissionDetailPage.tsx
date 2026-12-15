import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { Link, useParams } from 'react-router-dom';
import { Award, Calendar, Clock, Code2, Edit3, ExternalLink, Lock, MapPin, Send, Share2, Ticket, Video } from 'lucide-react';
import { AccountFrame } from '../../components/me/AccountFrame';
import { SubmissionCoSpeakersPanel } from '../../components/me/SubmissionCoSpeakersPanel';
import { Badge, Card } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { Modal } from '../../components/ui/Modal';
import { RemoteUpdateNotice } from '../../components/ui/RemoteUpdateNotice';
import { SafeMarkdown } from '../../components/ui/SafeMarkdown';
import { LoadingState } from '../../components/ui/Feedback';
import { TextInput } from '../../components/ui/FormFields';
import { Input } from '../../components/ui/Input';
import { Label } from '../../components/ui/Label';
import { SubmissionForm } from '../../components/submissions/SubmissionForm';
import { SlideUploader } from '../../components/submissions/SlideUploader';
import { SpeakerFeedbackSummaryCard } from '../../components/feedback/SpeakerFeedbackSummaryCard';
import {
  ApiError,
  apiFetch,
  getMySpeakerFeedbackSummary,
  resubmitMySpeakerSubmission,
  updateMySubmissionResources,
} from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import {
  computeEffectiveSubmissionStatus,
  formatDateRange,
  formatEventDateTime,
  submissionStatusBadgeTone,
} from '../../lib/format';
import { updateMySubmissionSlideSharing } from '../../lib/submissionFilesApi';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import {
  RESOURCE_URL_MAX_LENGTH,
  toSafeHttpsHref,
  validateOptionalHttpsUrl,
} from '../../lib/validation';
import { useRealtimeDirtyNotice } from '../../hooks/useRealtimeDirtyNotice';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import type {
  EventView,
  SpeakerOwnFeedbackSummaryView,
  SpeakerSubmissionView,
  SubmissionPayload,
} from '../../types/api';

function submissionStatusLabel(effectiveStatus: string): string {
  switch (effectiveStatus) {
    case 'pending': return 'Pending review';
    case 'revision_requested': return 'Changes requested';
    case 'approved': return 'Approved';
    case 'rejected': return 'Rejected';
    case 'withdrawn': return 'Withdrawn';
    case 'revoked': return 'Revoked';
    case 'event_cancelled': return 'Event canceled';
    case 'event_completed': return 'Completed';
    default: return effectiveStatus;
  }
}

export function MySubmissionDetailPage() {
  const { submissionId } = useParams<{ submissionId: string }>();

  const [submission, setSubmission] = useState<SpeakerSubmissionView | null>(null);
  const [coSpeakerDigest, setCoSpeakerDigest] = useState<SpeakerOwnFeedbackSummaryView | null>(null);
  useDocumentTitle(
    submission
      ? `${submission.topic_title} — My submission`
      : coSpeakerDigest
        ? `${coSpeakerDigest.talk_context.topic_title} — Co-speaker feedback`
        : null,
    { fallbackTitle: 'My speaker submission' },
  );
  const [eventInfo, setEventInfo] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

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
  const [formDirty, setFormDirty] = useState(false);
  const [recordingUrl, setRecordingUrl] = useState('');
  const [repoUrl, setRepoUrl] = useState('');
  const [savingResources, setSavingResources] = useState(false);
  const [resourceError, setResourceError] = useState<string | null>(null);
  const [resourceFieldErrors, setResourceFieldErrors] = useState<Record<string, string>>({});
  const [nowMs, setNowMs] = useState(() => Date.now());
  const resourcesDirty = Boolean(
    submission &&
      (recordingUrl !== (submission.recording_url ?? '') ||
        repoUrl !== (submission.repo_url ?? '')),
  );
  const { dialog: unsavedDialog } = useUnsavedChangesGuard(
    Boolean((editing && formDirty && !savingEdit) || (resourcesDirty && !savingResources)),
  );

  const submissionRef = useRef(submission);
  const coSpeakerDigestRef = useRef(coSpeakerDigest);
  useEffect(() => {
    submissionRef.current = submission;
  }, [submission]);
  useEffect(() => {
    coSpeakerDigestRef.current = coSpeakerDigest;
  }, [coSpeakerDigest]);

  const loadSubmission = useCallback(async (silent = false) => {
    if (!submissionId) return;
    await Promise.resolve();
    const skipSpinner = silent && (submissionRef.current !== null || coSpeakerDigestRef.current !== null);
    if (!skipSpinner) {
      setLoading(true);
      setLoadError(null);
      setCoSpeakerDigest(null);
    }
    try {
      const sub = await apiFetch<SpeakerSubmissionView>(
        `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}`,
      );
      setSubmission(sub);
      setRecordingUrl(sub.recording_url ?? '');
      setRepoUrl(sub.repo_url ?? '');
      setResourceFieldErrors({});
      setResourceError(null);
      setLoadError(null);
      setNowMs(Date.now());
      // Fetch event details best-effort to show speaker_materials_closes_at.
      apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(sub.event.id)}`)
        .then((ev) => {
          setEventInfo(ev);
          setNowMs(Date.now());
        })
        .catch(() => undefined);
    } catch (err) {
      if (err instanceof ApiError && err.status === 404) {
        try {
          const digest = await getMySpeakerFeedbackSummary(submissionId);
          setCoSpeakerDigest(digest);
          setSubmission(null);
          return;
        } catch {
          // Fall through to standard not-found error when neither primary nor accepted co-speaker.
        }
      }
      if (!skipSpinner) {
        setLoadError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (!skipSpinner) setLoading(false);
    }
  }, [submissionId]);

  const dirtyEditing = Boolean(
    (editing && formDirty && !savingEdit) || (resourcesDirty && !savingResources),
  );

  const {
    hasRemoteUpdate: hasRemoteSubmissionUpdate,
    dismiss: dismissRemoteSubmissionUpdate,
    syncNow: syncLatestSubmission,
  } = useRealtimeDirtyNotice({
    module: 'realtime.speaker_proposals',
    topics: ['me:submissions'],
    enabled: Boolean(submissionId),
    isDirty: dirtyEditing,
    onCleanUpdate: () => void loadSubmission(true),
  });

  const subEventId = submission?.event.id ?? coSpeakerDigest?.talk_context.event_id ?? null;

  useRealtimeDirtyNotice({
    module: 'realtime.event_details',
    topics: subEventId ? [`event:${subEventId}:detail`, `event:${subEventId}:schedule`] : [],
    enabled: Boolean(subEventId),
    isDirty: dirtyEditing,
    onCleanUpdate: () => void loadSubmission(true),
  });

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
      setActionMsg('Speaker proposal updated.');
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
          ? 'Slide sharing enabled for confirmed attendees.'
          : 'Slide sharing disabled.',
      );
    } catch (err) {
      setShareError(getFriendlyErrorMessage(err));
    } finally {
      togglingShareRef.current = false;
      setTogglingShare(false);
    }
  };

  const handleTogglePublicSlideSharing = async (allowPublic: boolean) => {
    if (!submission || togglingShareRef.current) return;
    togglingShareRef.current = true;
    setTogglingShare(true);
    setShareError(null);
    setActionMsg(null);
    try {
      const updated = await updateMySubmissionSlideSharing(
        submission.id,
        submission.speaker_share_slides,
        allowPublic,
      );
      setSubmission(updated);
      setActionMsg(
        allowPublic
          ? 'Public Resource Library slide sharing enabled (pending organizer approval).'
          : 'Public Resource Library slide sharing disabled.',
      );
    } catch (err) {
      setShareError(getFriendlyErrorMessage(err));
    } finally {
      togglingShareRef.current = false;
      setTogglingShare(false);
    }
  };

  const handleSaveResources = async (e: FormEvent) => {
    e.preventDefault();
    if (!submission || submission.resources_locked_by_admin || savingResources) return;
    setResourceError(null);
    setActionMsg(null);

    const errs: Record<string, string> = {};
    const recErr = validateOptionalHttpsUrl(recordingUrl, 'Recording URL', RESOURCE_URL_MAX_LENGTH);
    if (recErr) errs.recording_url = recErr;
    const repoErr = validateOptionalHttpsUrl(repoUrl, 'Repository URL', RESOURCE_URL_MAX_LENGTH);
    if (repoErr) errs.repo_url = repoErr;

    setResourceFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    setSavingResources(true);
    try {
      const updated = await updateMySubmissionResources(submission.id, {
        recording_url: recordingUrl.trim() || null,
        repo_url: repoUrl.trim() || null,
      });
      setSubmission(updated);
      setRecordingUrl(updated.recording_url ?? '');
      setRepoUrl(updated.repo_url ?? '');
      setResourceFieldErrors({});
      setActionMsg('Recording and repository links saved.');
    } catch (err) {
      setResourceFieldErrors(extractFieldErrors(err));
      setResourceError(getFriendlyErrorMessage(err));
    } finally {
      setSavingResources(false);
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
      setActionMsg('Speaker proposal resubmitted for review.');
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
      setActionMsg('Speaker proposal withdrawn.');
    } catch (err) {
      setWithdrawOpen(false);
      setEditError(getFriendlyErrorMessage(err));
    } finally {
      setWithdrawing(false);
    }
  };

  if (loading && !submission && !coSpeakerDigest) {
    return <LoadingState label="Loading speaker proposal details..." />;
  }

  if (coSpeakerDigest) {
    const ctx = coSpeakerDigest.talk_context;
    return (
      <AccountFrame>
        <div className="ui-flex-col [gap:var(--spacing-5)]">
          <div className="ui-flex ui-items-center ui-justify-between ui-gap-3 ui-flex-wrap">
            <Link
              to="/me/engagement"
              className="ui-flex min-h-7 ui-items-center text-sm text-subtle link-underline"
            >
              ← Back to my engagement
            </Link>
            <Button asChild variant="secondary" size="sm">
              <Link to={`/events/${encodeURIComponent(ctx.event_id)}`}>View event page</Link>
            </Button>
          </div>

          <Card>
            <div className="ui-flex ui-items-start ui-justify-between ui-gap-3 ui-flex-wrap">
              <div className="min-w-0 flex-1">
                <div className="ui-flex ui-items-center ui-gap-2 ui-flex-wrap">
                  <Badge tone="ink">Co-speaker</Badge>
                </div>
                <h1 className="page-title mt-3 mb-2">{ctx.topic_title}</h1>
                <p className="text-sm text-subtle m-0">
                  {ctx.event_title} · Primary speaker: {ctx.primary_speaker_name}
                </p>
              </div>
            </div>
          </Card>

          <SpeakerFeedbackSummaryCard
            submissionId={coSpeakerDigest.submission_id}
            initialSummary={coSpeakerDigest}
          />
        </div>
      </AccountFrame>
    );
  }

  if (loadError || !submission) {
    return (
      <Card>
        <Alert tone="destructive">{loadError || 'Proposal could not be found.'}</Alert>
        <div className="ui-mt-4">
          <Button asChild>
            <Link to="/me/participations?tab=submissions">
              Back to my proposals
            </Link>
          </Button>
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
  const speakerAllowPublicSlides = Boolean(submission.speaker_allow_public_slides);
  const adminPublicSlidesApproved = Boolean(submission.admin_public_slides_approved);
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
    <AccountFrame>
      <div className="ui-flex-col [gap:var(--spacing-5)]">
      <div className="ui-flex ui-items-center ui-justify-between ui-gap-3 ui-flex-wrap">
        <Link
          to="/me/participations?tab=submissions"
          className="ui-flex min-h-7 ui-items-center text-sm text-subtle link-underline"
        >
          ← Back to my proposals
        </Link>
        <Button asChild variant="secondary" size="sm">
          <Link to={`/events/${submission.event.id}`}>
            View event page
          </Link>
        </Button>
      </div>

      {actionMsg ? <Alert tone="success">{actionMsg}</Alert> : null}
      {editError && !editing ? <Alert tone="destructive">{editError}</Alert> : null}
      <RemoteUpdateNotice
        visible={hasRemoteSubmissionUpdate}
        message="This proposal or schedule was updated while you were editing. Your unsaved draft was preserved."
        onSyncLatest={() => syncLatestSubmission(() => loadSubmission(true))}
        onDismiss={dismissRemoteSubmissionUpdate}
      />

      {effective === 'event_completed' ? (
        <Alert
          tone="info"
          title={
            submission.status === 'pending' || submission.status === 'revision_requested'
              ? 'Event completed — Proposal not reviewed'
              : 'Event completed'
          }
        >
          {submission.status === 'pending' || submission.status === 'revision_requested'
            ? 'The event ended while the proposal was pending. Its effective status is "Event completed," and you can no longer edit, withdraw, upload, or delete slides. Existing slides can still be downloaded while they are retained after the event.'
            : 'This event has ended, so you can no longer edit or withdraw the proposal or change its slides. Approved slides can still be downloaded.'}
        </Alert>
      ) : effective === 'event_cancelled' ? (
        <Alert tone="warning" title="Event canceled">
          This event was canceled, so the proposal will no longer be reviewed. Editing,
          withdrawal, upload, and slide deletion are disabled. Existing slides can still be
          downloaded while they are retained.
        </Alert>
      ) : null}

      <Card>
        <div className="ui-flex ui-items-start ui-justify-between ui-gap-4 ui-flex-wrap">
          <div>
            <div className="ui-flex ui-items-center ui-gap-2 ui-flex-wrap">
              <Badge tone={submissionStatusBadgeTone(effective)}>
                {submissionStatusLabel(effective)}
              </Badge>
              {submission.estimated_duration_minutes ? (
                <Badge tone="outline" className="tabular-nums">
                  <Clock size={12} aria-hidden="true" />
                  {submission.estimated_duration_minutes} min
                </Badge>
              ) : null}
            </div>
            <h1 className="ui-m-0 ui-mt-3 text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">{submission.topic_title}</h1>
            <p className="ui-m-0 ui-mt-2 text-base text-text-muted">
              Event: <strong>{submission.event.title}</strong> · Starts{' '}
              {formatEventDateTime(submission.event.starts_at)}
            </p>

            {hasScheduledSlot || submission.session_room ? (
              <div className="ui-flex ui-items-center ui-gap-2 ui-flex-wrap mt-3">
                {hasScheduledSlot ? (
                  <Badge tone="neutral" className="tabular-nums">
                    <Calendar size={12} aria-hidden="true" />
                    Session time:{' '}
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
                <Badge tone="outline">Not scheduled</Badge>
              </div>
            ) : null}
          </div>

          <div className="ui-flex ui-items-center ui-gap-2 ui-flex-wrap">
            {submission.status === 'approved' &&
            submission.event.status === 'completed' &&
            submission.participation_id ? (
              <Button asChild variant="outline" size="sm">
                <Link
                  to={`/me/participations/${encodeURIComponent(submission.participation_id)}/certificate`}
                >
                  <Award size={14} aria-hidden="true" />
                  View certificate
                </Link>
              </Button>
            ) : null}
            {canViewTicket ? (
              <Button asChild size="sm">
                <Link to={`/me/participations/${encodeURIComponent(submission.participation_id)}/ticket`}>
                  <Ticket size={14} aria-hidden="true" />
                  View ticket
                </Link>
              </Button>
            ) : null}
            {canEdit && !editing ? (
              <Button variant="outline" size="sm" onClick={() => setEditing(true)}>
                <Edit3 size={14} />
                Edit proposal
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
                Resubmit
              </Button>
            ) : null}
            {canWithdraw ? (
              <Button
                variant="destructive-outline"
                size="sm"
                onClick={() => setWithdrawOpen(true)}
              >
                Withdraw
              </Button>
            ) : null}
          </div>
        </div>

        {submission.status === 'revision_requested' && effective === 'revision_requested' ? (
          <Alert tone="warning" title="Organizers requested changes" className="mt-4">
            <div>
              {submission.review_note ||
                'Update your proposal or slides based on the feedback, then select Resubmit.'}
            </div>
            {submission.reviewed_at ? (
              <div className="text-xs text-subtle mt-1">
                Requested {formatEventDateTime(submission.reviewed_at)}
              </div>
            ) : null}
          </Alert>
        ) : submission.status === 'revoked' ? (
          <Alert tone="destructive" title="Talk revoked by organizers" className="mt-4">
            <div>
              {submission.review_note ||
                'The organizers revoked this talk from the event agenda.'}
            </div>
            <div className="text-xs mt-1">
              The talk is no longer on the public agenda, its speaker ticket is no longer
              valid for check-in, and self-service applications for this event are blocked unless lifted by an organizer.
            </div>
            {submission.reviewed_at ? (
              <div className="text-xs text-subtle mt-1">
                Revoked {formatEventDateTime(submission.reviewed_at)}
              </div>
            ) : null}
          </Alert>
        ) : submission.review_note ? (
          <Alert
            tone={submission.status === 'rejected' ? 'destructive' : 'info'}
            title={
              submission.status === 'rejected'
                ? 'Rejection reason from organizers'
                : 'Feedback from organizers'
            }
            className="mt-4"
          >
            <div>{submission.review_note}</div>
            {submission.status === 'rejected' ? (
              <div className="text-xs mt-1">
                If speaker proposals are still open, you may submit a new proposal from the event page (unless restricted).
              </div>
            ) : null}
            {submission.reviewed_at ? (
              <div className="text-xs text-subtle mt-1">
                Reviewed {formatEventDateTime(submission.reviewed_at)}
              </div>
            ) : null}
          </Alert>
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
                speaker_allow_public_slides: speakerAllowPublicSlides,
              }}
              submitLabel="Save changes"
              submitting={savingEdit}
              formError={editError}
              fieldErrors={editFieldErrors}
              onSubmit={handleSaveEdit}
              onDirtyChange={setFormDirty}
              onCancel={() => {
                setEditing(false);
                setFormDirty(false);
                setEditError(null);
              }}
            />
          </div>
        ) : (
          <div className="ui-flex-col ui-gap-4 mt-5">
            <div>
              <div className="text-xs font-semibold text-subtle uppercase">Talk description</div>
              {submission.topic_description ? (
                <SafeMarkdown content={submission.topic_description} className="mt-1" />
              ) : (
                <p className="mt-1 text-muted m-0">No description provided.</p>
              )}
            </div>

            <div>
              <div className="text-xs font-semibold text-subtle uppercase">Speaker bio</div>
              <p className="mt-1 pre-line m-0">
                {submission.speaker_bio || 'Not provided.'}
              </p>
            </div>

            {submission.tags.length > 0 ? (
              <div>
                <div className="text-xs font-semibold text-subtle uppercase">Topic tags</div>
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
                  Private notes for organizers
                </div>
                <p className="mt-1 text-muted pre-line m-0">
                  {submission.notes_to_admin}
                </p>
              </div>
            ) : null}

            <div className="text-xs text-subtle tabular-nums">
              Submitted {formatEventDateTime(submission.submitted_at)} · Updated{' '}
              {formatEventDateTime(submission.updated_at)}
            </div>
          </div>
        )}
      </Card>

      <Card>
        <div className="ui-flex ui-items-start ui-justify-between ui-gap-3 ui-flex-wrap">
          <div>
            <h2 className="section-title mb-1">Share slides with attendees</h2>
            <p className="text-sm text-subtle m-0">
              Confirmed attendees can download presentation materials after the event starts and
              both approvals below are complete.
            </p>
          </div>
          {slidesSharedPublicly ? (
            <Badge tone="ink">Eligible to share</Badge>
          ) : (
            <Badge tone="outline">Private</Badge>
          )}
        </div>

        {shareError ? (
          <Alert tone="destructive" className="mt-3">
            {shareError}
          </Alert>
        ) : null}

        <div className="slide-gates-grid mt-4">
          <div className="slide-gate-box">
            <span className="text-xs font-semibold text-subtle uppercase">Speaker approval</span>
            <div>
              <Badge tone={speakerOptIn ? 'ink' : 'neutral'}>
                {speakerOptIn ? 'Sharing enabled' : 'Sharing not enabled'}
              </Badge>
            </div>
          </div>

          <div className="slide-gate-box">
            <span className="text-xs font-semibold text-subtle uppercase">
              Admin file approval
            </span>
            <div>
              <Badge tone={adminSlideApproved ? 'ink' : 'outline'}>
                {adminSlideApproved
                  ? 'File approved'
                  : submission.file
                    ? 'Pending admin file approval'
                    : 'No slide file'}
              </Badge>
            </div>
          </div>
        </div>

        <p className="text-xs text-subtle mt-3 m-0">
          Note: Uploading new slides or deleting the current file automatically resets admin file
          approval.
        </p>

        {canToggleSlideSharing ? (
          <div className="mt-4 ui-flex-col ui-gap-3">
            <div>
              <Button
                variant={speakerOptIn ? 'outline' : 'primary'}
                size="sm"
                loading={togglingShare}
                onClick={handleToggleSlideSharing}
              >
                <Share2 size={14} aria-hidden="true" />
                {speakerOptIn ? 'Turn off slide sharing' : 'Turn on slide sharing'}
              </Button>
            </div>
            <div className="flex items-start gap-2 pt-2 border-t border-border">
              <Input
                type="checkbox"
                id="speaker-allow-public-slides"
                className="size-7 min-w-7 shrink-0 p-0"
                checked={speakerAllowPublicSlides}
                disabled={!speakerOptIn || togglingShare}
                onChange={(event) => handleTogglePublicSlideSharing(event.target.checked)}
              />
              <div>
                <Label htmlFor="speaker-allow-public-slides" className="text-sm leading-snug">
                  Also allow public post-event download in the Community Resource Library
                </Label>
                <p className="text-xs text-subtle mt-1 mb-0">
                  {!speakerOptIn
                    ? 'Enable attendee slide sharing above before opting into the public Resource Library.'
                    : speakerAllowPublicSlides && adminPublicSlidesApproved
                      ? 'Approved by organizers for the public Resource Library after the event completes.'
                      : speakerAllowPublicSlides
                        ? 'Your public-library consent is recorded. Organizer approval and event completion are required before public download opens.'
                        : 'Optional: keep slides limited to confirmed attendees, or allow public post-event access once organizers approve.'}
                </p>
              </div>
            </div>
          </div>
        ) : null}
      </Card>

      {submission.status === 'approved' &&
      (submission.event.status === 'published' || submission.event.status === 'completed') ? (
        <Card id="talk-resources">
          <div className="ui-flex ui-items-start ui-justify-between ui-gap-3 ui-flex-wrap">
            <div>
              <h2 className="section-title mb-1">Recording &amp; repository links</h2>
              <p className="text-sm text-subtle m-0">
                Share https:// links to your talk recording and companion code or notes repository.
                Public links appear on the event page and your speaker portfolio.
              </p>
            </div>
            {submission.resources_locked_by_admin ? (
              <Badge tone="outline">
                <Lock size={12} aria-hidden="true" />
                Locked by organizer
              </Badge>
            ) : null}
          </div>

          {submission.resources_locked_by_admin ? (
            <Alert tone="info" className="mt-3">
              Organizers locked these resource links for this session. Contact an organizer if you
              need an update.
            </Alert>
          ) : null}

          {resourceError ? (
            <Alert tone="destructive" className="mt-3">
              {resourceError}
            </Alert>
          ) : null}

          <form className="form-stack mt-4" onSubmit={handleSaveResources} noValidate>
            <div className="grid-2">
              <TextInput
                id="speaker-recording-url"
                type="url"
                label="Recording URL (optional)"
                maxLength={RESOURCE_URL_MAX_LENGTH}
                placeholder="https://video.example.org/..."
                disabled={submission.resources_locked_by_admin || savingResources}
                value={recordingUrl}
                onChange={(e) => setRecordingUrl(e.target.value)}
                error={resourceFieldErrors.recording_url}
              />
              <TextInput
                id="speaker-repo-url"
                type="url"
                label="Repository / companion URL (optional)"
                maxLength={RESOURCE_URL_MAX_LENGTH}
                placeholder="https://github.com/..."
                disabled={submission.resources_locked_by_admin || savingResources}
                value={repoUrl}
                onChange={(e) => setRepoUrl(e.target.value)}
                error={resourceFieldErrors.repo_url}
              />
            </div>

            <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-3">
              {!submission.resources_locked_by_admin ? (
                <Button
                  type="submit"
                  size="sm"
                  loading={savingResources}
                  disabled={savingResources || !resourcesDirty}
                >
                  Save resource links
                </Button>
              ) : null}
              {toSafeHttpsHref(submission.recording_url, RESOURCE_URL_MAX_LENGTH) ? (
                <a
                  href={toSafeHttpsHref(submission.recording_url, RESOURCE_URL_MAX_LENGTH)!}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="inline-flex items-center gap-1.5 text-sm font-medium text-text-strong underline underline-offset-4"
                >
                  <Video size={14} aria-hidden="true" />
                  Watch recording
                  <ExternalLink size={12} aria-hidden="true" />
                </a>
              ) : null}
              {toSafeHttpsHref(submission.repo_url, RESOURCE_URL_MAX_LENGTH) ? (
                <a
                  href={toSafeHttpsHref(submission.repo_url, RESOURCE_URL_MAX_LENGTH)!}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="inline-flex items-center gap-1.5 text-sm font-medium text-text-strong underline underline-offset-4"
                >
                  <Code2 size={14} aria-hidden="true" />
                  View repository
                  <ExternalLink size={12} aria-hidden="true" />
                </a>
              ) : null}
            </div>
          </form>
        </Card>
      ) : null}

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

      <SubmissionCoSpeakersPanel
        submissionId={submission.id}
        canManageCoSpeakers={
          submission.event.status === 'published' &&
          effective !== 'event_completed' &&
          effective !== 'event_cancelled' &&
          ['pending', 'revision_requested', 'approved'].includes(submission.status)
        }
        showAudioRehearsal={submission.status === 'approved'}
      />

      <Modal
        open={withdrawOpen}
        title="Confirm proposal withdrawal"
        onClose={() => !withdrawing && setWithdrawOpen(false)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setWithdrawOpen(false)}
              disabled={withdrawing}
            >
              Keep proposal
            </Button>
            <Button variant="destructive" loading={withdrawing} onClick={handleWithdraw}>
              Confirm withdrawal
            </Button>
          </>
        }
      >
        <p className="text-muted m-0">
          After withdrawal, the talk will leave the review queue or agenda. You can still submit a new talk or register for the event while the relevant application window is open.
        </p>
      </Modal>
      {unsavedDialog}
      </div>
    </AccountFrame>
  );
}

import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { Link, useParams } from 'react-router-dom';
import {
  AlertTriangle,
  Check,
  Clock,
  Download,
  Edit3,
  FileText,
  Share2,
  Trash2,
  X,
  ExternalLink,
} from 'lucide-react';
import { Badge, Card } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { Modal } from '../../components/ui/Modal';
import { SafeMarkdown } from '../../components/ui/SafeMarkdown';
import { TextInput, TextareaField } from '../../components/ui/FormFields';
import { LoadingState } from '../../components/ui/Feedback';
import { FallbackStatus } from '../../components/submissions/FallbackStatus';
import { useAuth } from '../../context/AuthContext';
import {
  apiFetch,
  requestSpeakerSubmissionChanges,
  revokeAdminSpeakerSubmission,
} from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { countChars, toSafeHttpsHref } from '../../lib/validation';
import {
  computeEffectiveSubmissionStatus,
  DEFAULT_DISPLAY_TIME_ZONE,
  formatDateRange,
  formatEventDateTime,
  formatFileSize,
  submissionStatusBadgeTone,
  submissionStatusLabel,
  toDatetimeLocalValue,
  toIsoUtcOrNull,
} from '../../lib/format';
import { extractPresignedDownloadUrl, getAdminSubmissionFileDownloadUrl, updateAdminSubmissionSchedule } from '../../lib/submissionFilesApi';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { useI18n } from '../../i18n/I18nContext';
import type { AdminSpeakerSubmissionView, EventView } from '../../types/api';

export function AdminSubmissionDetailPage() {
  const { submissionId } = useParams<{ submissionId: string }>();
  const { locale, t } = useI18n();
  const { user } = useAuth();

  const [submission, setSubmission] = useState<AdminSpeakerSubmissionView | null>(null);
  const [eventInfo, setEventInfo] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());

  useDocumentTitle(
    submission
      ? t('routes.adminSubmissionDetailPrefix', { topic: submission.topic_title })
      : t('admin.submissions.detail.titleFallbackExact'),
  );

  const [approveNote, setApproveNote] = useState('');
  const [changesNote, setChangesNote] = useState('');
  const [changesNoteError, setChangesNoteError] = useState<string | null>(null);
  const [rejectNote, setRejectNote] = useState('');
  const [rejectNoteError, setRejectNoteError] = useState<string | null>(null);
  const [reviewing, setReviewing] = useState<'approve' | 'reject' | 'request_changes' | null>(
    null,
  );
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);

  const [revokeOpen, setRevokeOpen] = useState(false);
  const [revokeNote, setRevokeNote] = useState('');
  const [revokeNoteError, setRevokeNoteError] = useState<string | null>(null);
  const [revoking, setRevoking] = useState(false);

  const [downloadingSlide, setDownloadingSlide] = useState(false);
  const [downloadUrl, setDownloadUrl] = useState<string | null>(null);

  // Schedule & Slide-sharing state (API-73)
  const [sessionStartsAt, setSessionStartsAt] = useState('');
  const [sessionEndsAt, setSessionEndsAt] = useState('');
  const [sessionRoom, setSessionRoom] = useState('');
  const [displayOrderStr, setDisplayOrderStr] = useState('0');
  const scheduleEditedRef = useRef(false);
  const [scheduleFieldErrors, setScheduleFieldErrors] = useState<Record<string, string>>({});
  const [savingSchedule, setSavingSchedule] = useState(false);
  const [savingSlideApproval, setSavingSlideApproval] = useState(false);

  const syncScheduleFields = useCallback(
    (sub: AdminSpeakerSubmissionView, tz: string) => {
      setSessionStartsAt(toDatetimeLocalValue(sub.session_starts_at, tz));
      setSessionEndsAt(toDatetimeLocalValue(sub.session_ends_at, tz));
      setSessionRoom(sub.session_room ?? '');
      setDisplayOrderStr(String(sub.display_order ?? 0));
      scheduleEditedRef.current = false;
      setScheduleFieldErrors({});
    },
    [],
  );

  const loadDetail = useCallback(async () => {
    if (!submissionId) return;
    await Promise.resolve();
    setLoading(true);
    setLoadError(null);
    try {
      const sub = await apiFetch<AdminSpeakerSubmissionView>(
        `/api/v1/admin/speaker-submissions/${encodeURIComponent(submissionId)}`,
      );
      setSubmission(sub);
      setNowMs(Date.now());
      const initialTz = sub.event.timezone || DEFAULT_DISPLAY_TIME_ZONE;
      syncScheduleFields(sub, initialTz);

      apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(sub.event.id)}`)
        .then((ev) => {
          setEventInfo(ev);
          const resolvedTz = ev.timezone || initialTz;
          if (!scheduleEditedRef.current && resolvedTz !== initialTz) {
            setSessionStartsAt(toDatetimeLocalValue(sub.session_starts_at, resolvedTz));
            setSessionEndsAt(toDatetimeLocalValue(sub.session_ends_at, resolvedTz));
          }
        })
        .catch(() => undefined);
    } catch (err) {
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      setLoading(false);
    }
  }, [submissionId, syncScheduleFields]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadDetail();
    });
    return () => {
      active = false;
    };
  }, [loadDetail]);

  const eventTimezone =
    eventInfo?.timezone || submission?.event.timezone || DEFAULT_DISPLAY_TIME_ZONE;
  const eventStartsAt = eventInfo?.starts_at || submission?.event.starts_at || null;
  const eventEndsAt = eventInfo?.ends_at || submission?.event.ends_at || null;

  const handleDownloadSlide = async () => {
    if (!submission?.file) return;
    setDownloadingSlide(true);
    setActionError(null);
    try {
      const res = await getAdminSubmissionFileDownloadUrl(submission.id, submission.file.id);
      const url = extractPresignedDownloadUrl(res);
      if (!url) throw new Error(t('admin.submissions.detail.noDownloadUrlErr'));
      setDownloadUrl(url);
      window.open(url, '_blank', 'noopener,noreferrer');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err, locale));
    } finally {
      setDownloadingSlide(false);
    }
  };

  const handleApprove = async () => {
    if (!submission) return;
    setReviewing('approve');
    setActionError(null);
    setActionSuccess(null);
    try {
      const note = approveNote.trim();
      const updated = await apiFetch<AdminSpeakerSubmissionView>(
        `/api/v1/admin/speaker-submissions/${encodeURIComponent(submission.id)}/approve`,
        {
          method: 'POST',
          // Backend ValidJson requires a JSON object body even when review_note is omitted.
          body: note ? { review_note: note } : {},
        },
      );
      setSubmission(updated);
      setNowMs(Date.now());
      syncScheduleFields(updated, eventTimezone);
      setActionSuccess(t('admin.submissions.detail.approveSuccessExact'));
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err, locale));
    } finally {
      setReviewing(null);
    }
  };

  const handleRequestChanges = async () => {
    if (!submission) return;
    if (changesNote.includes('\0')) {
      setChangesNoteError(t('admin.submissions.detail.changesNoteInvalidChars'));
      return;
    }
    const note = changesNote.trim();
    const len = countChars(note);
    if (len < 1 || len > 1000) {
      setChangesNoteError(t('admin.submissions.detail.changesNoteRequired'));
      return;
    }
    setChangesNoteError(null);
    setReviewing('request_changes');
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await requestSpeakerSubmissionChanges(submission.id, note);
      setSubmission(updated);
      setNowMs(Date.now());
      setChangesNote('');
      setActionSuccess(t('admin.submissions.detail.changesSuccessExact'));
    } catch (err) {
      const fields = extractFieldErrors(err, locale);
      if (fields.review_note) {
        setChangesNoteError(fields.review_note);
      }
      setActionError(getFriendlyErrorMessage(err, locale));
    } finally {
      setReviewing(null);
    }
  };

  const handleReject = async () => {
    if (!submission) return;
    if (rejectNote.includes('\0')) {
      setRejectNoteError(t('admin.submissions.detail.rejectNoteInvalidChars'));
      return;
    }
    const note = rejectNote.trim();
    const len = countChars(note);
    if (len < 1 || len > 1000) {
      setRejectNoteError(t('admin.submissions.detail.rejectNoteRequired'));
      return;
    }
    setRejectNoteError(null);
    setReviewing('reject');
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await apiFetch<AdminSpeakerSubmissionView>(
        `/api/v1/admin/speaker-submissions/${encodeURIComponent(submission.id)}/reject`,
        {
          method: 'POST',
          body: { review_note: note },
        },
      );
      setSubmission(updated);
      setNowMs(Date.now());
      setActionSuccess(t('admin.submissions.detail.rejectSuccessExact'));
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err, locale));
    } finally {
      setReviewing(null);
    }
  };

  const handleRevokeSubmission = async (e: FormEvent) => {
    e.preventDefault();
    if (!submission) return;
    if (revokeNote.includes('\0')) {
      setRevokeNoteError(t('admin.submissions.detail.revokeNoteInvalidChars'));
      return;
    }
    const note = revokeNote.trim();
    const len = countChars(note);
    if (len < 1 || len > 1000) {
      setRevokeNoteError(t('admin.submissions.detail.revokeNoteRequired'));
      return;
    }
    setRevokeNoteError(null);
    setRevoking(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await revokeAdminSpeakerSubmission(submission.id, note);
      setSubmission(updated);
      setNowMs(Date.now());
      setRevokeOpen(false);
      setRevokeNote('');
      setActionSuccess(t('admin.submissions.detail.revokeSuccessExact'));
    } catch (err) {
      const fields = extractFieldErrors(err, locale);
      if (fields.review_note) {
        setRevokeNoteError(fields.review_note);
      }
      setActionError(getFriendlyErrorMessage(err, locale));
    } finally {
      setRevoking(false);
    }
  };

  const handleSaveSchedule = async (e: FormEvent) => {
    e.preventDefault();
    if (!submission) return;
    setActionError(null);
    setActionSuccess(null);

    const errs: Record<string, string> = {};
    const hasStart = sessionStartsAt.trim().length > 0;
    const hasEnd = sessionEndsAt.trim().length > 0;

    let startIso: string | null = null;
    let endIso: string | null = null;

    if (hasStart !== hasEnd) {
      const msg = t('admin.submissions.detail.scheduleBothRequired');
      if (!hasStart) errs.session_starts_at = msg;
      if (!hasEnd) errs.session_ends_at = msg;
    } else if (hasStart && hasEnd) {
      startIso = toIsoUtcOrNull(sessionStartsAt, eventTimezone, submission.session_starts_at);
      endIso = toIsoUtcOrNull(sessionEndsAt, eventTimezone, submission.session_ends_at);
      if (!startIso) {
        errs.session_starts_at = t('admin.submissions.detail.scheduleInvalidStart');
      }
      if (!endIso) {
        errs.session_ends_at = t('admin.submissions.detail.scheduleInvalidEnd');
      }
      if (startIso && endIso) {
        if (new Date(endIso) <= new Date(startIso)) {
          errs.session_ends_at = t('admin.submissions.detail.scheduleEndBeforeStart');
        } else {
          if (eventStartsAt && new Date(startIso) < new Date(eventStartsAt)) {
            errs.session_starts_at = t('admin.submissions.detail.scheduleBeforeEventStart');
          }
          if (eventEndsAt && new Date(endIso) > new Date(eventEndsAt)) {
            errs.session_ends_at = t('admin.submissions.detail.scheduleAfterEventEnd');
          }
        }
      }
    }

    const cleanRoom = sessionRoom.trim();
    if (cleanRoom.length > 120) {
      errs.session_room = t('admin.submissions.detail.scheduleRoomMax');
    }

    const parsedOrder = Number(displayOrderStr.trim() === '' ? '0' : displayOrderStr.trim());
    if (!Number.isInteger(parsedOrder) || parsedOrder < 0 || parsedOrder > 10000) {
      errs.display_order = t('admin.submissions.detail.scheduleOrderRange');
    }

    setScheduleFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    setSavingSchedule(true);
    try {
      const updated = await updateAdminSubmissionSchedule(submission.id, {
        session_starts_at: startIso,
        session_ends_at: endIso,
        session_room: cleanRoom || null,
        display_order: parsedOrder,
      });
      setSubmission(updated);
      syncScheduleFields(updated, eventTimezone);
      setActionSuccess(t('admin.submissions.detail.scheduleSaved'));
    } catch (err) {
      setScheduleFieldErrors(extractFieldErrors(err, locale));
      setActionError(getFriendlyErrorMessage(err, locale));
    } finally {
      setSavingSchedule(false);
    }
  };

  const handleClearScheduleSlot = async () => {
    if (!submission) return;
    setSavingSchedule(true);
    setActionError(null);
    setActionSuccess(null);
    setScheduleFieldErrors({});
    try {
      const updated = await updateAdminSubmissionSchedule(submission.id, {
        session_starts_at: null,
        session_ends_at: null,
      });
      setSubmission(updated);
      syncScheduleFields(updated, eventTimezone);
      setActionSuccess(t('admin.submissions.detail.scheduleCleared'));
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err, locale));
    } finally {
      setSavingSchedule(false);
    }
  };

  const handleToggleAdminSlideApproval = async (approve: boolean) => {
    if (!submission) return;
    setSavingSlideApproval(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await updateAdminSubmissionSchedule(submission.id, {
        admin_share_slides_approved: approve,
      });
      setSubmission(updated);
      setActionSuccess(
        approve
          ? t('admin.submissions.detail.slidesApprovedSuccess')
          : t('admin.submissions.detail.slidesRevokedSuccess'),
      );
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err, locale));
    } finally {
      setSavingSlideApproval(false);
    }
  };

  if (loading && !submission) {
    return <LoadingState label={t('admin.submissions.detail.loadingExact')} />;
  }

  if (loadError || !submission) {
    return (
      <Alert tone="destructive">{loadError || t('admin.submissions.detail.notFound')}</Alert>
    );
  }

  const effective = computeEffectiveSubmissionStatus(
    submission.status,
    submission.event.status,
    submission.effective_status,
  );
  const isSelfSubmission = user?.id === submission.applicant.id;
  const isEventPublished = submission.event.status === 'published';
  const isPendingOrRevision =
    submission.status === 'pending' || submission.status === 'revision_requested';
  const eventStartMs = Date.parse(submission.event.starts_at);
  const isEventUpcoming = Number.isNaN(eventStartMs) || eventStartMs > nowMs;
  const canReview = isPendingOrRevision && isEventPublished && !isSelfSubmission;
  const canRequestChanges =
    submission.status === 'pending' && isEventPublished && !isSelfSubmission;
  const canShowRevoke =
    submission.status === 'approved' && isEventPublished && isEventUpcoming;

  const hasActiveFile = Boolean(submission.file && submission.file.status === 'active');
  const speakerOptIn = Boolean(submission.speaker_share_slides);
  const adminSlideApproved = Boolean(submission.admin_share_slides_approved);
  const canApproveSlides =
    isEventPublished && hasActiveFile && !isSelfSubmission && !savingSlideApproval;
  const canClearSlot =
    isEventPublished &&
    !savingSchedule &&
    Boolean(
      submission.session_starts_at ||
        submission.session_ends_at ||
        sessionStartsAt.trim() ||
        sessionEndsAt.trim(),
    );

  return (
    <div className="flex flex-col gap-5">
      <div className="flex items-center justify-between gap-3 flex-wrap">
        <Link to="/admin/review" className="text-sm text-subtle link-underline">
          {t('admin.submissions.detail.backLink')}
        </Link>
        <Link
          to={`/admin/events/${submission.event.id}`}
          className="text-sm text-subtle link-underline"
        >
          {t('admin.submissions.detail.viewEventPrefix', { title: submission.event.title })}
        </Link>
      </div>

      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}

      {isPendingOrRevision && submission.event.status === 'completed' ? (
        <Alert tone="info" title={t('admin.submissions.detail.completedAlertTitle')}>
          {t('admin.submissions.detail.completedAlertBefore')}{' '}
          <strong>{submissionStatusLabel(effective, locale)}</strong>
          {t('admin.submissions.detail.completedAlertAfter')}
        </Alert>
      ) : isPendingOrRevision && submission.event.status === 'cancelled' ? (
        <Alert tone="warning" title={t('admin.submissions.detail.cancelledAlertTitle')}>
          {t('admin.submissions.detail.cancelledAlertBefore')}{' '}
          <strong>{submissionStatusLabel(effective, locale)}</strong>
          {t('admin.submissions.detail.cancelledAlertAfter')}
        </Alert>
      ) : null}

      {isSelfSubmission && isEventPublished && isPendingOrRevision ? (
        <Alert tone="warning" title={t('admin.submissions.detail.selfPolicyTitle')}>
          {t('admin.submissions.detail.selfPolicyBody')}
        </Alert>
      ) : null}

      <Card>
        <div className="flex items-start justify-between gap-4 flex-wrap">
          <div>
            <div className="flex items-center gap-2 flex-wrap">
              <Badge tone={submissionStatusBadgeTone(effective)}>
                {submissionStatusLabel(effective, locale)}
              </Badge>
              {submission.estimated_duration_minutes ? (
                <Badge tone="outline" className="tabular-nums">
                  <Clock size={12} aria-hidden="true" />
                  {t('admin.submissions.detail.durationMinutes', {
                    minutes: submission.estimated_duration_minutes,
                  })}
                </Badge>
              ) : null}
            </div>
            <h1 className="page-title mt-3">{submission.topic_title}</h1>
            <p className="page-subtitle">
              {t('admin.submissions.detail.eventWord')}{' '}
              <strong>{submission.event.title}</strong> ·{' '}
              {t('admin.submissions.detail.startsWord')}{' '}
              {formatEventDateTime(submission.event.starts_at, locale)}
            </p>
          </div>
        </div>

        <hr className="divider" />

        <div className="grid-2">
          <div>
            <div className="text-xs font-semibold text-subtle uppercase">
              {t('admin.submissions.detail.speakerApplicantUpper')}
            </div>
            <div className="font-semibold mt-1">{submission.applicant.name}</div>
            <div className="text-sm text-muted">{submission.applicant.email}</div>
            {submission.applicant.headline ? (
              <div className="text-sm text-muted mt-1">{submission.applicant.headline}</div>
            ) : null}
            {submission.applicant.bio ? (
              <p className="text-sm mt-2">{submission.applicant.bio}</p>
            ) : null}
            {(() => {
              const safeGithub = toSafeHttpsHref(submission.applicant.github_url);
              const safeLinkedin = toSafeHttpsHref(submission.applicant.linkedin_url);
              const safeWebsite = toSafeHttpsHref(submission.applicant.website_url);
              const links = [
                safeGithub ? { href: safeGithub, label: 'GitHub' } : null,
                safeLinkedin ? { href: safeLinkedin, label: 'LinkedIn' } : null,
                safeWebsite ? { href: safeWebsite, label: 'Website' } : null,
              ].filter((item): item is { href: string; label: string } => item !== null);
              if (links.length === 0) return null;
              return (
                <div className="speaker-links-row mt-2">
                  {links.map((item) => (
                    <a
                      key={item.label}
                      href={item.href}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="speaker-link-pill"
                    >
                      <span>{item.label}</span>
                      <ExternalLink size={12} aria-hidden="true" />
                    </a>
                  ))}
                </div>
              );
            })()}
          </div>
          <div className="text-xs text-subtle tabular-nums">
            <div>
              {t('admin.submissions.detail.submittedAtLabel')}{' '}
              {formatEventDateTime(submission.submitted_at, locale)}
            </div>
            <div className="mt-1">
              {t('admin.submissions.detail.updatedAtLabel')}{' '}
              {formatEventDateTime(submission.updated_at, locale)}
            </div>
          </div>
        </div>

        <div className="flex flex-col gap-4 mt-5">
          <div>
            <div className="text-xs font-semibold text-subtle uppercase">
              {t('admin.submissions.detail.topicDescUpper')}
            </div>
            {submission.topic_description ? (
              <SafeMarkdown content={submission.topic_description} className="mt-1" />
            ) : (
              <p className="mt-1 text-muted m-0">{t('admin.submissions.detail.noTopicDesc')}</p>
            )}
          </div>

          <div>
            <div className="text-xs font-semibold text-subtle uppercase">
              {t('admin.submissions.detail.bioUpper')}
            </div>
            <p className="mt-1 pre-line m-0">
              {submission.speaker_bio || t('admin.submissions.detail.noBioProvided')}
            </p>
          </div>

          {submission.tags.length > 0 ? (
            <div className="tag-list">
              {submission.tags.map((tag) => (
                <Badge key={tag} tone="outline">
                  #{tag}
                </Badge>
              ))}
            </div>
          ) : null}

          {submission.notes_to_admin ? (
            <div className="card card-compact bg-sidebar">
              <div className="text-xs font-semibold text-subtle uppercase">
                {t('admin.submissions.detail.internalNotesUpper')}
              </div>
              <p className="mt-1 pre-line m-0">{submission.notes_to_admin}</p>
            </div>
          ) : null}
          <FallbackStatus fallback={submission.attendee_fallback} audience="admin" />
        </div>
      </Card>

      <Card>
        <h2 className="section-title">{t('admin.submissions.detail.slideSectionTitle')}</h2>
        {submission.file ? (
          <div className="flex items-center justify-between gap-4 flex-wrap">
            <div className="flex items-start gap-3">
              <FileText size={20} className="icon-inline-top" aria-hidden="true" />
              <div>
                <div className="font-medium">{submission.file.original_filename}</div>
                <div className="text-xs text-subtle mt-1 tabular-nums">
                  {submission.file.file_kind.toUpperCase()}
                  {submission.file.size_bytes != null
                    ? ` · ${formatFileSize(submission.file.size_bytes)}`
                    : ''}
                  {submission.file.completed_at
                    ? t('admin.submissions.detail.fileCompletedAt', {
                        time: formatEventDateTime(submission.file.completed_at, locale),
                      })
                    : ''}
                  {t('admin.submissions.detail.fileStatusLabel', {
                    status: submission.file.status,
                  })}
                </div>
                {downloadUrl ? (
                  <div className="mt-2 text-xs">
                    <a
                      href={downloadUrl}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="link-underline font-medium"
                    >
                      {t('admin.submissions.detail.openDirectDownload')}
                    </a>
                  </div>
                ) : null}
              </div>
            </div>

            <Button variant="outline" loading={downloadingSlide} onClick={handleDownloadSlide}>
              <Download size={15} />
              {t('admin.submissions.detail.downloadSlideBtn')}
            </Button>
          </div>
        ) : (
          <p className="text-muted m-0">{t('admin.submissions.detail.noSlidesUploaded')}</p>
        )}
      </Card>

      {submission.status === 'approved' ? (
        <Card id="schedule">
          <h2 className="section-title">{t('admin.submissions.detail.scheduleTitle')}</h2>
          <p className="text-sm text-subtle m-0">
            {t('admin.submissions.detail.scheduleDesc')}
            {eventStartsAt && eventEndsAt ? (
              <>
                {' '}
                {t('admin.submissions.detail.eventWindowPrefix')}{' '}
                <strong>{formatDateRange(eventStartsAt, eventEndsAt, locale)}</strong>{' '}
                {t('admin.submissions.detail.tzInputParensBefore')}{' '}
                <strong>{eventTimezone}</strong>
                {t('admin.submissions.detail.tzInputParensAfter')}
              </>
            ) : (
              <>
                {' '}
                {t('admin.submissions.detail.tzInputStandalone')}{' '}
                <strong>{eventTimezone}</strong>.
              </>
            )}
          </p>

          <form className="form-stack mt-4" onSubmit={handleSaveSchedule} noValidate>
            <div className="grid-2">
              <TextInput
                id="session-starts-at"
                type="datetime-local"
                step="any"
                label={t('admin.submissions.detail.sessionStartLabel')}
                disabled={!isEventPublished || savingSchedule}
                value={sessionStartsAt}
                onChange={(e) => {
                  setSessionStartsAt(e.target.value);
                  scheduleEditedRef.current = true;
                }}
                error={scheduleFieldErrors.session_starts_at}
              />

              <TextInput
                id="session-ends-at"
                type="datetime-local"
                step="any"
                label={t('admin.submissions.detail.sessionEndLabel')}
                disabled={!isEventPublished || savingSchedule}
                value={sessionEndsAt}
                onChange={(e) => {
                  setSessionEndsAt(e.target.value);
                  scheduleEditedRef.current = true;
                }}
                error={scheduleFieldErrors.session_ends_at}
              />
            </div>

            <div className="grid-2">
              <TextInput
                id="session-room"
                label={t('admin.submissions.detail.sessionRoomLabel')}
                maxLength={120}
                placeholder={t('admin.submissions.detail.sessionRoomPlaceholder')}
                disabled={!isEventPublished || savingSchedule}
                value={sessionRoom}
                onChange={(e) => {
                  setSessionRoom(e.target.value);
                  scheduleEditedRef.current = true;
                }}
                error={scheduleFieldErrors.session_room}
              />

              <TextInput
                id="session-display-order"
                type="number"
                min={0}
                max={10000}
                label={t('admin.submissions.detail.displayOrderLabel')}
                disabled={!isEventPublished || savingSchedule}
                value={displayOrderStr}
                onChange={(e) => {
                  setDisplayOrderStr(e.target.value);
                  scheduleEditedRef.current = true;
                }}
                error={scheduleFieldErrors.display_order}
                hint={t('admin.submissions.detail.displayOrderHint')}
              />
            </div>

            <div className="flex items-center gap-2 flex-wrap">
              <Button
                type="submit"
                disabled={!isEventPublished || savingSchedule}
                loading={savingSchedule}
              >
                {t('admin.submissions.detail.saveScheduleBtn')}
              </Button>
              <Button
                type="button"
                variant="outline"
                disabled={!canClearSlot}
                onClick={handleClearScheduleSlot}
              >
                <Trash2 size={14} aria-hidden="true" />
                {t('admin.submissions.detail.clearSlotBtn')}
              </Button>
            </div>
          </form>

          <hr className="divider" />

          <div>
            <h3 className="section-title mb-1">
              {t('admin.submissions.detail.slideShareHeading')}
            </h3>
            <p className="text-sm text-subtle m-0">
              {t('admin.submissions.detail.slideShareDesc')}
            </p>

            <div className="slide-gates-grid mt-3">
              <div className="slide-gate-box">
                <span className="text-xs font-semibold text-subtle uppercase">
                  {t('admin.submissions.detail.speakerGateLabel')}
                </span>
                <div>
                  <Badge tone={speakerOptIn ? 'ink' : 'neutral'}>
                    {speakerOptIn
                      ? t('admin.submissions.detail.speakerOptedIn')
                      : t('admin.submissions.detail.speakerOptedOut')}
                  </Badge>
                </div>
              </div>

              <div className="slide-gate-box">
                <span className="text-xs font-semibold text-subtle uppercase">
                  {t('admin.submissions.detail.adminGateLabel')}
                </span>
                <div>
                  <Badge tone={adminSlideApproved ? 'ink' : 'outline'}>
                    {adminSlideApproved
                      ? t('admin.submissions.detail.adminSlideApproved')
                      : t('admin.submissions.detail.adminSlidePending')}
                  </Badge>
                </div>
              </div>
            </div>

            {isSelfSubmission && !adminSlideApproved ? (
              <Alert tone="warning" className="mt-3">
                {t('admin.submissions.detail.selfSlideWarning')}
              </Alert>
            ) : !hasActiveFile && !adminSlideApproved ? (
              <p className="text-xs text-subtle mt-3 m-0">
                {t('admin.submissions.detail.needActiveFileNote')}
              </p>
            ) : null}

            <div className="mt-4">
              {adminSlideApproved ? (
                <Button
                  variant="destructive-outline"
                  size="sm"
                  disabled={!isEventPublished || savingSlideApproval}
                  loading={savingSlideApproval}
                  onClick={() => handleToggleAdminSlideApproval(false)}
                >
                  {t('admin.submissions.detail.revokeSlideShareBtn')}
                </Button>
              ) : (
                <Button
                  variant="outline"
                  size="sm"
                  disabled={!canApproveSlides}
                  loading={savingSlideApproval}
                  onClick={() => handleToggleAdminSlideApproval(true)}
                >
                  <Share2 size={14} aria-hidden="true" />
                  {t('admin.submissions.detail.approveSlideShareBtn')}
                </Button>
              )}
            </div>
          </div>
        </Card>
      ) : null}

      {submission.status !== 'pending' ? (
        <Card>
          <h2 className="section-title">{t('admin.submissions.detail.outcomeTitle')}</h2>
          <div className="text-sm text-muted">
            {t('admin.submissions.detail.outcomeStatusLabel')}{' '}
            <strong>{submissionStatusLabel(effective, locale)}</strong>
            {submission.reviewed_by
              ? t('admin.submissions.detail.outcomeBy', { name: submission.reviewed_by.name })
              : ''}
            {submission.reviewed_at
              ? t('admin.submissions.detail.outcomeAt', {
                  time: formatEventDateTime(submission.reviewed_at, locale),
                })
              : ''}
          </div>
          {submission.review_note ? (
            <Alert
              tone={
                submission.status === 'rejected' || submission.status === 'revoked'
                  ? 'destructive'
                  : submission.status === 'revision_requested'
                    ? 'warning'
                    : 'info'
              }
              className="mt-3"
            >
              {submission.review_note}
            </Alert>
          ) : null}
        </Card>
      ) : null}

      {canShowRevoke ? (
        <Card className="danger-zone-card">
          <h2 className="section-title">{t('admin.submissions.detail.revokeZoneTitle')}</h2>
          <p className="text-sm text-muted">{t('admin.submissions.detail.revokeZoneDesc')}</p>
          {isSelfSubmission ? (
            <Alert tone="info">
              {t('admin.submissions.detail.revokeSelfBefore')}{' '}
              <Link to={`/me/submissions/${submission.id}`} className="link-underline font-medium">
                {t('admin.submissions.detail.revokeSelfLink')}
              </Link>{' '}
              {t('admin.submissions.detail.revokeSelfAfter')}
            </Alert>
          ) : (
            <Button
              variant="destructive-outline"
              onClick={() => {
                setRevokeNote('');
                setRevokeNoteError(null);
                setRevokeOpen(true);
              }}
            >
              <AlertTriangle size={14} aria-hidden="true" />
              {t('admin.submissions.detail.revokeZoneTitle')}
            </Button>
          )}
        </Card>
      ) : null}

      {isPendingOrRevision && !isEventPublished ? (
        <Card>
          <h2 className="section-title">{t('admin.submissions.detail.reviewStatusCardTitle')}</h2>
          <div className="text-sm text-muted">
            {t('admin.submissions.detail.effectiveStatusLabel')}{' '}
            <strong>{submissionStatusLabel(effective, locale)}</strong>
          </div>
          <p className="text-sm text-subtle mt-2 m-0">
            {submission.event.status === 'completed'
              ? t('admin.submissions.detail.lockedCompleted')
              : submission.event.status === 'cancelled'
                ? t('admin.submissions.detail.lockedCancelled')
                : t('admin.submissions.detail.lockedDraft')}
          </p>
        </Card>
      ) : isPendingOrRevision && isEventPublished ? (
        <div className={submission.status === 'pending' ? 'grid-3' : 'grid-2'}>
          <Card>
            <h2 className="section-title">{t('admin.submissions.detail.approveCardTitle')}</h2>
            <p className="text-sm text-muted">{t('admin.submissions.detail.approveCardDesc')}</p>
            <TextareaField
              id="approve-note"
              label={t('admin.submissions.detail.approveNoteLabel')}
              placeholder={t('admin.submissions.detail.approveNotePlaceholder')}
              value={approveNote}
              onChange={(e) => setApproveNote(e.target.value)}
            />
            <div className="mt-4">
              <Button
                disabled={!canReview || reviewing !== null}
                loading={reviewing === 'approve'}
                onClick={handleApprove}
              >
                <Check size={15} />
                {t('admin.submissions.detail.approveBtn')}
              </Button>
            </div>
          </Card>

          {submission.status === 'pending' ? (
            <Card>
              <h2 className="section-title">{t('admin.submissions.detail.revisionCardTitle')}</h2>
              <p className="text-sm text-muted">
                {t('admin.submissions.detail.revisionBefore')}{' '}
                <strong>{t('admin.submissions.detail.revisionStrong')}</strong>{' '}
                {t('admin.submissions.detail.revisionAfter')}
              </p>
              {submission.attendee_fallback?.intent_status === 'requested' ? (
                <Alert tone="info" className="mb-3">
                  {t('admin.submissions.detail.revisionFallbackNote')}
                </Alert>
              ) : null}
              <TextareaField
                id="request-changes-note"
                label={t('admin.submissions.detail.revisionInputLabel')}
                required
                placeholder={t('admin.submissions.detail.revisionInputPlaceholder')}
                value={changesNote}
                onChange={(e) => {
                  setChangesNote(e.target.value);
                  if (changesNoteError) setChangesNoteError(null);
                }}
                error={changesNoteError ?? undefined}
              />
              <div className="mt-4">
                <Button
                  variant="outline"
                  disabled={!canRequestChanges || reviewing !== null}
                  loading={reviewing === 'request_changes'}
                  onClick={handleRequestChanges}
                >
                  <Edit3 size={15} aria-hidden="true" />
                  {t('admin.submissions.detail.requestRevisionBtn')}
                </Button>
              </div>
            </Card>
          ) : null}

          <Card>
            <h2 className="section-title">{t('admin.submissions.detail.rejectCardTitle')}</h2>
            <p className="text-sm text-muted">{t('admin.submissions.detail.rejectCardDesc')}</p>
            {submission.attendee_fallback?.intent_status === 'requested' ? (
              <Alert tone="info" className="mb-3">
                {t('admin.submissions.detail.rejectFallbackNote')}
              </Alert>
            ) : null}
            <TextareaField
              id="reject-note"
              label={t('admin.submissions.detail.rejectInputLabel')}
              required
              placeholder={t('admin.submissions.detail.rejectInputPlaceholder')}
              value={rejectNote}
              onChange={(e) => {
                setRejectNote(e.target.value);
                if (rejectNoteError) setRejectNoteError(null);
              }}
              error={rejectNoteError ?? undefined}
            />
            <div className="mt-4">
              <Button
                variant="destructive"
                disabled={!canReview || reviewing !== null}
                loading={reviewing === 'reject'}
                onClick={handleReject}
              >
                <X size={15} />
                {t('admin.submissions.detail.rejectBtn')}
              </Button>
            </div>
          </Card>
        </div>
      ) : null}

      <Modal
        open={revokeOpen}
        title={t('admin.submissions.detail.revokeZoneTitle')}
        onClose={() => !revoking && setRevokeOpen(false)}
        footer={
          <>
            <Button
              variant="secondary"
              disabled={revoking}
              onClick={() => setRevokeOpen(false)}
            >
              {t('common.cancel')}
            </Button>
            <Button
              type="submit"
              form="revoke-submission-form"
              variant="destructive"
              loading={revoking}
            >
              {t('admin.submissions.detail.revokeConfirmBtnExact')}
            </Button>
          </>
        }
      >
        <form
          id="revoke-submission-form"
          className="form-stack"
          onSubmit={handleRevokeSubmission}
          noValidate
        >
          <Alert tone="warning">{t('admin.submissions.detail.revokeModalWarning')}</Alert>
          <TextareaField
            id="revoke-submission-note"
            label={t('admin.submissions.detail.revokeInputLabel')}
            required
            autoFocus
            rows={4}
            placeholder={t('admin.submissions.detail.revokeInputPlaceholder')}
            disabled={revoking}
            value={revokeNote}
            onChange={(e) => {
              setRevokeNote(e.target.value);
              if (revokeNoteError) setRevokeNoteError(null);
            }}
            error={revokeNoteError ?? undefined}
            hint={t('admin.submissions.detail.revokeInputHint')}
          />
        </form>
      </Modal>
    </div>
  );
}

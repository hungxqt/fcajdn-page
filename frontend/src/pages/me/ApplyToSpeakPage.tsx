import { useEffect, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { Alert } from '../../components/ui/Alert';
import { LoadingState } from '../../components/ui/Feedback';
import { SubmissionForm } from '../../components/submissions/SubmissionForm';
import { useAuth } from '../../context/AuthContext';
import { useI18n } from '../../i18n/I18nContext';
import { apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatDateRange } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import {
  isActiveAttendeeParticipationStatus,
  type EventView,
  type SpeakerSubmissionView,
  type SubmissionPayload,
} from '../../types/api';

export function ApplyToSpeakPage() {
  const { eventId } = useParams<{ eventId: string }>();
  const navigate = useNavigate();
  const { user, refreshUser } = useAuth();
  const { t } = useI18n();

  const [event, setEvent] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  const matchedEvent =
    event && eventId && event.id.toLowerCase() === eventId.toLowerCase() ? event : null;
  useDocumentTitle(
    matchedEvent
      ? t('routes.applyToSpeakWithEvent', { title: matchedEvent.title })
      : t('routes.applyToSpeakFallback'),
  );

  const [submitting, setSubmitting] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  useEffect(() => {
    if (!eventId) return;
    let active = true;
    apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`)
      .then((ev) => {
        if (active) setEvent(ev);
      })
      .catch((err) => {
        if (active) setLoadError(getFriendlyErrorMessage(err));
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [eventId]);

  const handleSubmit = async (payload: SubmissionPayload) => {
    if (!eventId) return;
    setSubmitting(true);
    setFormError(null);
    setFieldErrors({});
    try {
      const created = await apiFetch<SpeakerSubmissionView>(
        `/api/v1/events/${encodeURIComponent(eventId)}/speaker-submissions`,
        {
          method: 'POST',
          body: payload,
        },
      );
      if (payload.save_as_default_bio) {
        await refreshUser().catch(() => undefined);
      }
      navigate(`/me/submissions/${created.id}`, { replace: true });
    } catch (err) {
      setFieldErrors(extractFieldErrors(err));
      setFormError(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  if (loading) {
    return <LoadingState label={t('me.submissions.apply.loadingEvent')} />;
  }

  if (loadError || !event) {
    return (
      <Card>
        <Alert tone="destructive">{loadError || t('me.submissions.apply.notFoundFallback')}</Alert>
        <div className="mt-4">
          <Link to="/events" className="btn btn-primary">
            {t('me.submissions.apply.backToEventsBtn')}
          </Link>
        </div>
      </Card>
    );
  }

  const participation = event.viewer?.participation ?? null;
  const activeAttendee =
    participation?.type === 'attendee' &&
    isActiveAttendeeParticipationStatus(participation.status);
  const pendingAttendee =
    participation?.type === 'attendee' && participation.status === 'pending';
  const waitlistedAttendee =
    participation?.type === 'attendee' && participation.status === 'waitlisted';
  const activeSpeaker =
    participation?.type === 'speaker' &&
    (participation.status === 'pending' || participation.status === 'approved');
  const windowClosed =
    event.status !== 'published' || !event.speaker_application_window.is_open;
  const quotaFull =
    event.max_speakers !== null && event.approved_speaker_count >= event.max_speakers;

  return (
    <div className="flex flex-col gap-5 page-container-760">
      <div>
        <Link
          to={`/events/${event.id}`}
          className="text-sm text-subtle link-underline"
        >
          {t('me.submissions.apply.backToEventLink')}
        </Link>
        <h1 className="page-title mt-2">{t('me.submissions.apply.pageTitle')}</h1>
        <p className="page-subtitle">
          {t('me.submissions.apply.eventPrefix')} <strong>{event.title}</strong> ·{' '}
          {formatDateRange(event.starts_at, event.ends_at)}
        </p>
      </div>

      {activeAttendee ? (
        <Card>
          <Alert tone="warning" title={t('me.submissions.apply.conflictTitle')}>
            {pendingAttendee
              ? t('me.submissions.apply.conflictPending')
              : waitlistedAttendee
                ? t('me.submissions.apply.conflictWaitlisted')
                : t('me.submissions.apply.conflictRegistered')}
          </Alert>
          <div className="flex gap-2 mt-4">
            <Link to={`/events/${event.id}`} className="btn btn-primary">
              {pendingAttendee
                ? t('me.submissions.apply.backPendingAction')
                : waitlistedAttendee
                  ? t('me.submissions.apply.backWaitlistAction')
                  : t('me.submissions.apply.backCancelTicketAction')}
            </Link>
            <Link to="/me/participations" className="btn btn-secondary">
              {t('me.submissions.apply.myParticipationsBtn')}
            </Link>
          </div>
        </Card>
      ) : activeSpeaker && participation?.submission_id ? (
        <Card>
          <Alert tone="info" title={t('me.submissions.apply.alreadySubmittedTitle')}>
            {t('me.submissions.apply.alreadySubmittedBody')}
          </Alert>
          <div className="mt-4">
            <Link
              to={`/me/submissions/${participation.submission_id}`}
              className="btn btn-primary"
            >
              {t('me.submissions.apply.viewMySubmissionBtn')}
            </Link>
          </div>
        </Card>
      ) : windowClosed || quotaFull ? (
        <Card>
          <Alert tone="destructive">
            {quotaFull
              ? t('me.submissions.apply.quotaFullError')
              : t('me.submissions.apply.windowClosedError')}
          </Alert>
          <div className="mt-4">
            <Link to={`/events/${event.id}`} className="btn btn-primary">
              {t('me.submissions.apply.backToEventPageBtn')}
            </Link>
          </div>
        </Card>
      ) : (
        <Card>
          <SubmissionForm
            key={user?.id ?? 'anon'}
            initialValues={{ speaker_bio: user?.default_speaker_bio ?? '' }}
            showSaveAsDefaultBio
            defaultBioPrefilled={Boolean(user?.default_speaker_bio)}
            submitLabel={t('me.submissions.apply.submitLabel')}
            fallback={{
              alreadyRequested: false,
              initialReason: '',
              registrationOpen: event.registration_window?.is_open ?? true,
            }}
            submitting={submitting}
            formError={formError}
            fieldErrors={fieldErrors}
            onSubmit={handleSubmit}
            onCancel={() => navigate(`/events/${event.id}`)}
          />
        </Card>
      )}
    </div>
  );
}

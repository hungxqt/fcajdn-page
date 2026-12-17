import { useCallback, useEffect, useState } from 'react';
import { Link, useLocation, useNavigate, useParams } from 'react-router-dom';
import { useRealtimeDirtyNotice } from '../../hooks/useRealtimeDirtyNotice';
import { Alert } from '../../components/ui/Alert';
import { RemoteUpdateNotice } from '../../components/ui/RemoteUpdateNotice';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { LoadingState } from '../../components/ui/Feedback';
import { SpeakerWizardStepper, type SpeakerProposalPayload, type SpeakerProposalRejection, type SpeakerProposalResult } from '../../components/events/SpeakerWizardStepper';
import { useAuth } from '../../context/AuthContext';
import { ApiError, apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { registrationStatusLabel } from '../../lib/format';
import { isProfileIncompleteError, missingProfileItems, missingProfileLabels, profileRedirectPath } from '../../lib/profile';
import type { EventView, SpeakerSubmissionView } from '../../types/api';

export function ApplyToSpeakPage() {
  const { eventId } = useParams<{ eventId: string }>();
  const navigate = useNavigate();
  const location = useLocation();
  const { user, refreshUser } = useAuth();
  const [event, setEvent] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [intakeReloadFailed, setIntakeReloadFailed] = useState(false);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [missingProfile, setMissingProfile] = useState<string[] | null>(null);

  const matchedEvent =
    event && eventId && event.id.toLowerCase() === eventId.toLowerCase() ? event : null;
  const searchParams = new URLSearchParams(location.search);
  const topicRequestId = searchParams.get('topic_request_id') || '';
  const prefillTopicTitle = searchParams.get('title') || '';
  useDocumentTitle(
    matchedEvent ? `Apply to speak: ${matchedEvent.title}` : 'Apply to speak',
  );

  const loadEventSilent = useCallback(async () => {
    if (!eventId) return;
    try {
      const refreshed = await apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`);
      setEvent(refreshed);
    } catch {
      // Ignore silent background refresh failures.
    }
  }, [eventId]);

  useEffect(() => {
    if (!eventId) return;
    let active = true;
    apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`)
      .then((loadedEvent) => { if (active) setEvent(loadedEvent); })
      .catch((error) => { if (active) setLoadError(getFriendlyErrorMessage(error)); })
      .finally(() => { if (active) setLoading(false); });
    return () => { active = false; };
  }, [eventId]);

  const reloadIntake = async (): Promise<SpeakerProposalRejection> => {
    if (!eventId) return { submitted: false };
    setFieldErrors({});
    try {
      const refreshed = await apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`);
      setEvent(refreshed);
      setIntakeReloadFailed(false);
      setFormError('The registration questions changed. Review the updated questions and try again.');
      return { submitted: false, attendeeReview: { questions: refreshed.intake_questions ?? [] } };
    } catch {
      setIntakeReloadFailed(true);
      setFormError('Could not reload the registration questions. Try reloading the questions again.');
      return { submitted: false, attendeeReview: {} };
    }
  };

  const resolvedEventId = event?.id ?? eventId ?? '';
  const initialParticipation =
    event?.viewer?.speaker_participation ??
    (event?.viewer?.participation?.type === 'speaker' ? event.viewer.participation : null);
  const initialIsRestricted = Boolean(event?.viewer?.self_service_restricted);
  const initialActiveSpeaker = Boolean(
    initialParticipation && ['pending', 'approved', 'revision_requested'].includes(initialParticipation.status),
  );

  const {
    hasRemoteUpdate: hasRemoteEventUpdate,
    dismiss: dismissRemoteEventUpdate,
    syncNow: syncLatestEvent,
  } = useRealtimeDirtyNotice({
    module: 'realtime.event_details',
    topics: resolvedEventId ? [`event:${resolvedEventId}:detail`] : [],
    enabled: Boolean(resolvedEventId),
    isDirty: Boolean(event && !initialIsRestricted && !initialActiveSpeaker),
    onCleanUpdate: loadEventSilent,
  });

  const handleSubmit = async (payload: SpeakerProposalPayload): Promise<SpeakerProposalResult> => {
    if (!eventId) return { submitted: false };
    setSubmitting(true);
    setFormError(null);
    setFieldErrors({});
    setMissingProfile(null);
    try {
      const requestBody: SpeakerProposalPayload = topicRequestId
        ? { ...payload, topic_request_id: topicRequestId }
        : payload;
      const created = await apiFetch<SpeakerSubmissionView>(`/api/v1/events/${encodeURIComponent(eventId)}/speaker-submissions`, { method: 'POST', body: requestBody });
      if (payload.save_as_default_bio) {
        await refreshUser().catch(() => undefined);
      }
      navigate(`/me/submissions/${created.id}`, { replace: true });
      return { submitted: true };
    } catch (error) {
      if (isProfileIncompleteError(error)) {
        // Stay on the page so the drafted proposal is kept; the user opens the profile form on purpose.
        setMissingProfile(missingProfileItems(error));
        return { submitted: false };
      }
      const errors = extractFieldErrors(error);
      const invalidAttendeeField = Object.keys(errors).find((field) =>
        field === 'attendee_reason' || field.startsWith('attendee_answers.'),
      );
      if (error instanceof ApiError && payload.apply_as_attendee) {
        const unknownQuestion = Object.keys(errors).some((field) =>
          field.startsWith('attendee_answers.') && !event?.intake_questions?.some(
            ({ id }) => field === `attendee_answers.${id}`,
          ),
        );
        if (error.code === 'invalid_intake_questions' || unknownQuestion) {
          return await reloadIntake();
        }
        if (error.code === 'event_not_open_for_registration') {
          setEvent((current) => current && ({
            ...current,
            registration_window: { ...current.registration_window, is_open: false },
          }));
          return { submitted: false, attendeeReview: {} };
        }
        if (error.code === 'application_limit_reached') {
          setFormError('You reached the attendee application limit for this event. Uncheck the attendee option to submit your speaker proposal.');
          return { submitted: false, attendeeReview: { field: 'apply_as_attendee' } };
        }
      }
      setFieldErrors(errors);
      setFormError(getFriendlyErrorMessage(error));
      return { submitted: false, attendeeReview: invalidAttendeeField ? { field: invalidAttendeeField } : undefined };
    } finally {
      setSubmitting(false);
    }
  };

  if (loading) return <LoadingState label="Checking event details..." />;
  if (loadError || !event || !user) {
    return (
      <Card className="mx-auto max-w-(--layout-reading-max)">
        <Alert tone="destructive">{loadError || 'Event could not be found.'}</Alert>
        <Button asChild className="ui-mt-6 text-text-inverse"><Link to="/events">Back to events</Link></Button>
      </Card>
    );
  }

  const participation = event.viewer?.speaker_participation ?? (event.viewer?.participation?.type === 'speaker' ? event.viewer.participation : null);
  const attendee = event.viewer?.attendee_participation ?? (event.viewer?.participation?.type === 'attendee' ? event.viewer.participation : null);
  const hasActiveAttendee = attendee?.status === 'pending' || attendee?.status === 'registered';
  const profileMissing = missingProfile ?? (user.profile && !user.profile.complete
    ? missingProfileLabels(user.profile.missing_fields)
    : null);
  const isRestricted = Boolean(event.viewer?.self_service_restricted);
  const restriction = event.viewer?.restriction ?? null;
  const activeSpeaker = Boolean(participation && ['pending', 'approved', 'revision_requested'].includes(participation.status));

  return (
    <div data-slot="speaker-apply-page" className="mx-auto grid w-full max-w-(--layout-container-max) grid-cols-4 ui-gap-6 pb-ext-64 pt-7 md:grid-cols-8 lg:grid-cols-12">
      <div className="col-span-4 ui-flex ui-flex-col ui-gap-6 md:col-span-6 md:col-start-2 lg:col-span-6 lg:col-start-4">
        <header>
          <Link to={`/events/${event.id}`} className="ui-flex min-h-8 ui-items-center rounded-sm text-sm text-text-muted underline underline-offset-4 focus-visible:shadow-focus">Back to event details</Link>
          <h1 className="ui-mt-4 ui-m-0 text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">Submit a talk</h1>
          <p className="ui-mt-4 ui-m-0 break-words text-text-muted">{event.title}</p>
        </header>

        <RemoteUpdateNotice
          visible={hasRemoteEventUpdate}
          message="Event details or registration questions were updated while you were drafting. Sync latest when ready."
          onSyncLatest={() => syncLatestEvent(loadEventSilent)}
          onDismiss={dismissRemoteEventUpdate}
        />

        {isRestricted ? (
          <Card className="ui-flex ui-flex-col ui-gap-4">
            <Alert tone="destructive" title="Self-service applications are blocked for this event">
              <p className="ui-m-0">
                Your participation access for this event was revoked by an organizer. Self-service speaker proposals and attendee applications are disabled unless a Global Admin lifts the restriction.
              </p>
              {restriction?.reason ? (
                <p className="ui-m-0 mt-2 text-xs">Reason: {restriction.reason}</p>
              ) : null}
            </Alert>
            <Button asChild variant="outline" className="w-fit">
              <Link to={`/events/${event.id}`}>Back to event details</Link>
            </Button>
          </Card>
        ) : activeSpeaker && participation?.submission_id ? (
          <Card><Alert tone="info" title="You already have a proposal for this event">Open your current proposal to view its status or edit it.</Alert><Button asChild className="ui-mt-6 text-text-inverse"><Link to={`/me/submissions/${participation.submission_id}`}>Open proposal</Link></Button></Card>
        ) : (
          <Card className="p-6">
            {participation?.status === 'rejected' ? (
              <Alert tone="info" className="ui-mb-4">
                Your previous speaker proposal for this event was rejected. Submitting now creates a new proposal while preserving your previous submission record.
              </Alert>
            ) : null}
            <SpeakerWizardStepper
              key={`${event.id}:${user.id}`}
              eventId={event.id}
              userId={user.id}
              defaultSpeakerBio={user.default_speaker_bio ?? ''}
              initialTopicTitle={prefillTopicTitle}
              showSaveAsDefaultBio
              deadline={event.speaker_application_window.closes_at}
              windowOpen={event.speaker_application_window.is_open}
              registrationOpen={event.status === 'published' && event.registration_window.is_open}
              questions={event.intake_questions}
              attendeeStatus={hasActiveAttendee ? registrationStatusLabel(attendee.effective_status ?? attendee.status) : undefined}
              missingProfileItems={profileMissing}
              onUpdateProfile={() => navigate(profileRedirectPath(`${location.pathname}${location.search}`))}
              submitting={submitting}
              formError={formError}
              fieldErrors={fieldErrors}
              onReloadQuestions={intakeReloadFailed ? reloadIntake : undefined}
              onSubmit={handleSubmit}
              onCancel={() => navigate(`/events/${event.id}`)}
            />
          </Card>
        )}
      </div>
    </div>
  );
}

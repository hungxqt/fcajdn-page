import { useEffect, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router-dom';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { LoadingState } from '../../components/ui/Feedback';
import { SpeakerWizardStepper } from '../../components/events/SpeakerWizardStepper';
import { useAuth } from '../../context/AuthContext';
import { apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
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
  const [event, setEvent] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  const matchedEvent =
    event && eventId && event.id.toLowerCase() === eventId.toLowerCase() ? event : null;
  useDocumentTitle(
    matchedEvent ? `Apply to speak: ${matchedEvent.title}` : 'Apply to speak',
  );

  useEffect(() => {
    if (!eventId) return;
    let active = true;
    apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`)
      .then((loadedEvent) => { if (active) setEvent(loadedEvent); })
      .catch((error) => { if (active) setLoadError(getFriendlyErrorMessage(error)); })
      .finally(() => { if (active) setLoading(false); });
    return () => { active = false; };
  }, [eventId]);

  const handleSubmit = async (payload: SubmissionPayload): Promise<boolean> => {
    if (!eventId) return false;
    setSubmitting(true);
    setFormError(null);
    setFieldErrors({});
    try {
      const created = await apiFetch<SpeakerSubmissionView>(`/api/v1/events/${encodeURIComponent(eventId)}/speaker-submissions`, { method: 'POST', body: payload });
      if (payload.save_as_default_bio) {
        await refreshUser().catch(() => undefined);
      }
      navigate(`/me/submissions/${created.id}`, { replace: true });
      return true;
    } catch (error) {
      setFieldErrors(extractFieldErrors(error));
      setFormError(getFriendlyErrorMessage(error));
      return false;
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
    ['pending', 'approved', 'revision_requested'].includes(participation.status);
  const quotaFull = event.max_speakers !== null && event.approved_speaker_count >= event.max_speakers;

  return (
    <div data-slot="speaker-apply-page" className="mx-auto grid w-full max-w-(--layout-container-max) grid-cols-4 ui-gap-6 pb-ext-64 pt-7 md:grid-cols-8 lg:grid-cols-12">
      <div className="col-span-4 ui-flex ui-flex-col ui-gap-6 md:col-span-6 md:col-start-2 lg:col-span-6 lg:col-start-4">
        <header>
          <Link to={`/events/${event.id}`} className="ui-flex min-h-8 ui-items-center rounded-sm text-sm text-text-muted underline underline-offset-4 focus-visible:shadow-focus">Back to event details</Link>
          <h1 className="ui-mt-4 ui-m-0 text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">Submit a talk</h1>
          <p className="ui-mt-4 ui-m-0 break-words text-text-muted">{event.title}</p>
        </header>

        {activeAttendee ? (
          <Card>
            <Alert tone="warning" title="You cannot submit a talk right now">
              {pendingAttendee
                ? 'You have a registration application pending review for this event. Withdraw your application first if you want to switch to applying as a speaker.'
                : waitlistedAttendee
                  ? 'You are on the waitlist for this event. Leave the waitlist first if you want to apply as a speaker.'
                  : 'You already hold an attendee ticket for this event. Cancel your attendee registration first if you want to apply as a speaker.'}
            </Alert>
            <Button asChild className="ui-mt-6 text-text-inverse">
              <Link to={`/events/${event.id}`}>
                {pendingAttendee
                  ? 'Return to event to withdraw'
                  : waitlistedAttendee
                    ? 'Return to event to leave waitlist'
                    : 'Return to event to cancel ticket'}
              </Link>
            </Button>
          </Card>
        ) : activeSpeaker && participation?.submission_id ? (
          <Card><Alert tone="info" title="You already have a proposal for this event">Open your current proposal to view its status or edit it.</Alert><Button asChild className="ui-mt-6 text-text-inverse"><Link to={`/me/submissions/${participation.submission_id}`}>Open proposal</Link></Button></Card>
        ) : quotaFull ? (
          <Card><Alert tone="destructive">This event has reached its speaker limit.</Alert><Button className="ui-mt-6" onClick={() => navigate(`/events/${event.id}`)}>Back to event</Button></Card>
        ) : (
          <Card className="p-6">
            <SpeakerWizardStepper
              key={user.id}
              eventId={event.id}
              userId={user.id}
              defaultSpeakerBio={user.default_speaker_bio ?? ''}
              showSaveAsDefaultBio
              deadline={event.speaker_application_window.closes_at}
              windowOpen={event.speaker_application_window.is_open}
              registrationOpen={event.registration_window?.is_open ?? true}
              submitting={submitting}
              formError={formError}
              fieldErrors={fieldErrors}
              onSubmit={handleSubmit}
              onCancel={() => navigate(`/events/${event.id}`)}
            />
          </Card>
        )}
      </div>
    </div>
  );
}

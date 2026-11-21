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
import type { EventView, SpeakerSubmissionView, SubmissionPayload } from '../../types/api';

export function ApplyToSpeakPage() {
  const { eventId } = useParams<{ eventId: string }>();
  const navigate = useNavigate();
  const { user } = useAuth();
  const [event, setEvent] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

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
  const activeAttendee = participation?.type === 'attendee' && ['registered', 'pending', 'waitlisted'].includes(participation.status);
  const activeSpeaker = participation?.type === 'speaker' && ['pending', 'approved', 'revision_requested'].includes(participation.status);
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
          <Card><Alert tone="warning" title="You cannot submit a talk right now">You have a registration application pending review for this event. Manage the current application before changing roles.</Alert><Button asChild className="ui-mt-6 text-text-inverse"><Link to="/me/participations">Open my registrations</Link></Button></Card>
        ) : activeSpeaker && participation?.submission_id ? (
          <Card><Alert tone="info" title="You already have a proposal for this event">Open your current proposal to view its status or edit it.</Alert><Button asChild className="ui-mt-6 text-text-inverse"><Link to={`/me/submissions/${participation.submission_id}`}>Open proposal</Link></Button></Card>
        ) : quotaFull ? (
          <Card><Alert tone="destructive">This event has reached its speaker limit.</Alert><Button className="ui-mt-6" onClick={() => navigate(`/events/${event.id}`)}>Back to event</Button></Card>
        ) : (
          <Card className="p-6">
            <SpeakerWizardStepper
              eventId={event.id}
              userId={user.id}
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

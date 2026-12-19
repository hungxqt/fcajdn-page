import { Maximize2, Minimize2 } from 'lucide-react';
import { useEffect, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { EventQrCode } from '../../components/events/EventQrCode';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { LoadingState } from '../../components/ui/Feedback';
import { useAuth } from '../../context/AuthContext';
import { usePresenterFullscreen } from '../../hooks/usePresenterFullscreen';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { eventQrLink } from '../../lib/eventQr';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { EventView } from '../../types/api';

export function AdminEventFeedbackPresenterPage() {
  const { eventId = '' } = useParams<{ eventId: string }>();
  const { isAdmin } = useAuth();
  return <FeedbackPresenter key={`${eventId}:${isAdmin}`} eventId={eventId} isAdmin={isAdmin} />;
}

function FeedbackPresenter({ eventId, isAdmin }: { eventId: string; isAdmin: boolean }) {
  const [eventTitle, setEventTitle] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const { isFullscreen, fullscreenError, toggleFullscreen } = usePresenterFullscreen();
  const link = eventQrLink(eventId, 'feedback');
  const encodedEventId = encodeURIComponent(eventId);
  const exitHref = isAdmin ? `/admin/events/${encodedEventId}?tab=feedback` : '/me/staff-events';

  useDocumentTitle(eventTitle ? `${eventTitle} — Feedback QR` : 'Feedback QR Presenter');

  useEffect(() => {
    const controller = new AbortController();
    const endpoint = isAdmin
      ? `/api/v1/admin/events/${encodedEventId}`
      : `/api/v1/events/${encodedEventId}`;

    void apiFetch<Pick<EventView, 'title' | 'viewer'>>(endpoint, { signal: controller.signal })
      .then((event) => {
        if (controller.signal.aborted) return;
        if (isAdmin || event.viewer?.staff_role === 'co_organizer') {
          setEventTitle(event.title);
        } else {
          setError('Access denied. Only organizers assigned to this event can present its feedback QR.');
        }
      })
      .catch((err: unknown) => {
        if (!controller.signal.aborted) setError(getFriendlyErrorMessage(err));
      });

    return () => controller.abort();
  }, [encodedEventId, isAdmin, attempt]);

  return (
    <div className="theme-stage poll-presenter-root feedback-presenter-root" data-slot="feedback-presenter-page">
      <header className="poll-presenter-header">
        <Button asChild variant="outline" className="ui-touch-target">
          <Link to={exitHref}>Exit</Link>
        </Button>
        {eventTitle ? (
          <Button type="button" variant="outline" className="ui-touch-target" onClick={() => void toggleFullscreen()}>
            {isFullscreen ? <Minimize2 aria-hidden="true" /> : <Maximize2 aria-hidden="true" />}
            {isFullscreen ? 'Exit full screen' : 'Full screen'}
          </Button>
        ) : null}
      </header>

      <div className="feedback-presenter-content">
        {fullscreenError ? <Alert tone="destructive">{fullscreenError}</Alert> : null}
        {error ? (
          <Alert
            tone="destructive"
            title="Could not open the feedback presenter"
            action={
              <Button type="button" size="sm" variant="secondary" onClick={() => {
                setError(null);
                setAttempt((previous) => previous + 1);
              }}>
                Try again
              </Button>
            }
          >
            {error}
          </Alert>
        ) : eventTitle ? (
          <>
            <div className="min-w-0 max-w-full">
              <h1 className="feedback-presenter-title" title={eventTitle}>{eventTitle}</h1>
              <p className="ui-m-0 ui-mt-2 text-base text-text-inverse">{link.prompt}</p>
            </div>
            <div className="feedback-presenter-qr">
              <EventQrCode link={link} size={768} />
            </div>
            <code className="max-w-full break-all text-sm text-text-inverse">{link.url.replace(/^https?:\/\//, '')}</code>
          </>
        ) : (
          <LoadingState label="Preparing feedback QR…" />
        )}
      </div>
    </div>
  );
}

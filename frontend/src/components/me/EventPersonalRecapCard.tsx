import { useCallback, useEffect, useState } from 'react';
import { Award, CheckCircle2, Sparkles } from 'lucide-react';
import { useEventStream } from '../../hooks/useEventStream';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { generateMyEventRecap, getMyEventRecap } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import type { UserEventRecapView } from '../../types/api';

export function EventPersonalRecapCard({
  eventId,
  eventStatus,
}: {
  eventId: string;
  eventStatus: string;
}) {
  const [recap, setRecap] = useState<UserEventRecapView | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [generating, setGenerating] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadExisting = useCallback(async (signal?: AbortSignal) => {
    await Promise.resolve();
    if (signal?.aborted) return;
    try {
      const existing = await getMyEventRecap(eventId, signal);
      setRecap(existing && typeof existing.id === 'string' ? existing : null);
    } catch {
      setRecap(null);
    } finally {
      if (!signal?.aborted) setLoaded(true);
    }
  }, [eventId]);

  useEffect(() => {
    if (eventStatus !== 'completed') return;
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadExisting(controller.signal);
      }
    });
    return () => controller.abort();
  }, [eventStatus, loadExisting]);

  useEventStream({
    module: 'realtime.event_details',
    topics: [`event:${eventId}:detail`],
    enabled: Boolean(eventId) && eventStatus === 'completed',
    onEvent: () => void loadExisting(),
    onResync: () => void loadExisting(),
  });

  useEventStream({
    module: 'realtime.attendee_registration',
    topics: ['me:tickets'],
    enabled: Boolean(eventId) && eventStatus === 'completed',
    onEvent: () => void loadExisting(),
    onResync: () => void loadExisting(),
  });

  if (eventStatus !== 'completed') return null;

  const handleGenerate = async () => {
    if (generating) return;
    setGenerating(true);
    setError(null);
    try {
      const next = await generateMyEventRecap(eventId);
      setRecap(next);
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setGenerating(false);
    }
  };

  return (
    <Card>
      <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
        <div>
          <h2 className="section-title mb-1 flex items-center gap-2">
            <Sparkles className="size-ext-16" aria-hidden="true" />
            Personal event recap
          </h2>
          <p className="text-sm text-text-muted ui-m-0">
            A summary of your attendance, Q&amp;A participation, talks, and badges earned for {eventStatus === 'completed' ? 'this completed event' : 'this event'}.
          </p>
        </div>
        <Button type="button" size="sm" variant={recap ? 'outline' : 'primary'} loading={generating} onClick={() => void handleGenerate()}>
          {recap ? 'Refresh recap' : 'Generate my recap'}
        </Button>
      </div>

      {error ? <Alert tone="destructive" className="mt-3">{error}</Alert> : null}

      {recap ? (
        <div className="mt-4 ui-flex ui-flex-col ui-gap-4">
          <div className="grid grid-cols-1 ui-gap-3 sm:grid-cols-3">
            <ui-card variant="muted">
              <div className="text-xs text-text-muted">Role</div>
              <div className="mt-1 font-semibold text-text-strong">{recap.summary.role_summary}</div>
            </ui-card>
            <ui-card variant="muted">
              <div className="text-xs text-text-muted">Attendance</div>
              <div className="mt-1 font-semibold text-text-strong flex items-center gap-1">
                {recap.summary.checked_in ? (
                  <>
                    <CheckCircle2 className="size-ext-16" aria-hidden="true" />
                    Checked in
                  </>
                ) : (
                  'Registered (no check-in)'
                )}
              </div>
            </ui-card>
            <ui-card variant="muted">
              <div className="text-xs text-text-muted">Community impact</div>
              <div className="mt-1 font-semibold text-text-strong tabular-nums">
                {recap.summary.questions_asked_count} Q&amp;A questions · {recap.summary.total_event_attendees_checked_in} attendees
              </div>
            </ui-card>
          </div>

          {recap.summary.badges_earned.length > 0 ? (
            <div>
              <div className="text-xs font-semibold uppercase text-text-muted mb-2">Badges earned</div>
              <div className="ui-flex ui-flex-wrap ui-gap-2">
                {recap.summary.badges_earned.map((b) => (
                  <Badge key={b.slug} tone="ink">
                    <Award className="size-3" aria-hidden="true" />
                    {b.name}
                  </Badge>
                ))}
              </div>
            </div>
          ) : null}

          <p className="text-xs text-text-subtle ui-m-0 tabular-nums">
            Generated {formatEventDateTime(recap.generated_at)}
            {recap.summary.certificate_code ? ` · Certificate ${recap.summary.certificate_code}` : ''}
          </p>
        </div>
      ) : loaded ? (
        <p className="text-sm text-text-subtle mt-3 ui-m-0">
          Click &ldquo;Generate my recap&rdquo; to build a personalized summary snapshot.
        </p>
      ) : null}
    </Card>
  );
}

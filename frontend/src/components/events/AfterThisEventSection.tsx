import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { Award, MessageSquare, Mic, Sparkles } from 'lucide-react';
import { Link, useLocation } from 'react-router-dom';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge } from '../ui/Card';
import { LoadingState } from '../ui/Feedback';
import { ShareCardDialog } from '../share/ShareCardDialog';
import { EventPhotoGallerySection } from './EventPhotoGallerySection';
import { HubRow } from './EventMaterialsList';
import { useEventMaterialRows } from './useEventMaterialRows';
import { useAuth } from '../../context/AuthContext';
import { useEventStream } from '../../hooks/useEventStream';
import { ApiError, apiFetch, generateMyEventRecap, getMyEventRecap } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatReadableDateTime } from '../../lib/eventFormat';
import type { ShareCardPayload } from '../../lib/shareCards';
import type {
  EventView,
  ListResponse,
  MyEventFeedbackStateView,
  PublicProgramItemView,
  UserEventRecapView,
} from '../../types/api';

/** Fragments used by the post-event email and the resource library (`#materials`, `#feedback`, ...). */
const DEEP_LINK_IDS = [
  'after-this-event',
  'materials',
  'photos',
  'feedback',
  'talk-feedback',
  'certificate',
  'personal-recap',
];

const FEEDBACK_CLOSED_REASONS = new Set(['window_closed', 'feedback_window_closed']);

export interface AfterThisEventSectionProps {
  event: EventView;
  program: ListResponse<PublicProgramItemView> | null;
  programLoading: boolean;
  programError: string | null;
  onRetryProgram: () => void;
  canAccessFeedback: boolean;
  nowMs: number;
  eventPath: string;
}

type PhotosState = 'pending' | 'shown' | 'none';
type RecapLoadState = 'loading' | 'ready' | 'missing' | 'error';

export function AfterThisEventSection({
  event,
  program,
  programLoading,
  programError,
  onRetryProgram,
  canAccessFeedback,
  nowMs,
  eventPath,
}: AfterThisEventSectionProps) {
  const { user } = useAuth();
  const { hash } = useLocation();

  const viewer = event.viewer ?? null;
  const isRestricted = Boolean(viewer?.self_service_restricted);
  const isCompleted = event.status === 'completed';
  const confirmedAttendee =
    viewer?.attendee_participation?.status === 'registered' ? viewer.attendee_participation : null;
  const approvedSpeaker =
    viewer?.speaker_participation?.status === 'approved'
      ? viewer.speaker_participation
      : viewer?.co_speaker_participation?.status === 'approved'
        ? viewer.co_speaker_participation
        : null;
  // Feedback, certificates and the personal recap belong to confirmed attendees and approved
  // speakers. Guests, other signed-in members and restricted viewers do not see the section.
  const isParticipant = Boolean(user) && !isRestricted && Boolean(confirmedAttendee || approvedSpeaker);

  // ---- Event materials --------------------------------------------------------------------
  const { rows: materialRows, slideDownloadError } = useEventMaterialRows({ event, program, eventPath });
  const hasListedMaterials = materialRows.length > 0;
  const [photosState, setPhotosState] = useState<PhotosState>('pending');
  const handlePhotosAvailability = useCallback((shown: boolean) => {
    setPhotosState(shown ? 'shown' : 'none');
  }, []);
  const programPending = programLoading && !program;
  const materialsSettled = !programPending && photosState !== 'pending';
  const showMaterialsEmpty =
    materialsSettled && !programError && !hasListedMaterials && photosState === 'none';

  // ---- Event feedback (confirmed attendees) -------------------------------------------------
  const feedbackEnabled = isParticipant && Boolean(confirmedAttendee) && canAccessFeedback;
  const [feedbackState, setFeedbackState] = useState<MyEventFeedbackStateView | null>(null);
  const [feedbackError, setFeedbackError] = useState<string | null>(null);
  const [feedbackLoading, setFeedbackLoading] = useState(false);
  const loadFeedbackState = useCallback(
    async (signal?: AbortSignal) => {
      if (!feedbackEnabled) return;
      setFeedbackLoading(true);
      setFeedbackError(null);
      try {
        const res = await apiFetch<MyEventFeedbackStateView>(
          `/api/v1/events/${encodeURIComponent(event.id)}/my-feedback`,
          { signal },
        );
        if (signal?.aborted) return;
        setFeedbackState(res);
      } catch (err) {
        if (signal?.aborted || (err instanceof DOMException && err.name === 'AbortError')) return;
        setFeedbackError(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted) setFeedbackLoading(false);
      }
    },
    [event.id, feedbackEnabled],
  );
  useEffect(() => {
    if (!feedbackEnabled) return undefined;
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) void loadFeedbackState(controller.signal);
    });
    return () => controller.abort();
  }, [feedbackEnabled, loadFeedbackState]);

  // ---- Personal recap (confirmed attendees and approved speakers) --------------------------
  const recapEnabled = isParticipant && isCompleted;
  const [recap, setRecap] = useState<UserEventRecapView | null>(null);
  const [recapLoadState, setRecapLoadState] = useState<RecapLoadState>('loading');
  const [recapGenerating, setRecapGenerating] = useState(false);
  const [recapGenerateError, setRecapGenerateError] = useState<string | null>(null);
  const [recapOpen, setRecapOpen] = useState(() => hash === '#personal-recap');
  const [shareCardPayload, setShareCardPayload] = useState<ShareCardPayload | null>(null);
  const recapRef = useRef(recap);
  useEffect(() => {
    recapRef.current = recap;
  }, [recap]);

  const loadPersonalRecap = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      if (!recapEnabled) return;
      const skipSpinner = silent && recapRef.current !== null;
      if (!skipSpinner) {
        setRecapLoadState('loading');
      }
      try {
        const res = await getMyEventRecap(event.id, signal);
        if (signal?.aborted) return;
        setRecap(res);
        setRecapLoadState('ready');
      } catch (err) {
        if (signal?.aborted || (err instanceof DOMException && err.name === 'AbortError')) return;
        if (err instanceof ApiError && (err.status === 404 || err.code === 'recap_not_found')) {
          setRecap(null);
          setRecapLoadState('missing');
        } else if (!skipSpinner) {
          setRecap(null);
          setRecapLoadState('error');
        }
      }
    },
    [event.id, recapEnabled],
  );

  useEventStream({
    module: 'realtime.attendee_registration',
    topics: ['me:tickets'],
    enabled: recapEnabled,
    onEvent: () => void loadPersonalRecap(undefined, true),
    onResync: () => void loadPersonalRecap(undefined, true),
  });
  useEventStream({
    module: 'realtime.event_details',
    topics: [`event:${event.id}:detail`],
    enabled: recapEnabled,
    onEvent: () => void loadPersonalRecap(undefined, true),
    onResync: () => void loadPersonalRecap(undefined, true),
  });
  useEffect(() => {
    if (!recapEnabled) return undefined;
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) void loadPersonalRecap(controller.signal);
    });
    return () => controller.abort();
  }, [recapEnabled, loadPersonalRecap]);

  const handleGenerateRecap = async () => {
    setRecapGenerating(true);
    setRecapGenerateError(null);
    try {
      const res = await generateMyEventRecap(event.id);
      setRecap(res);
      setRecapLoadState('ready');
      setRecapOpen(true);
    } catch (err) {
      setRecapGenerateError(getFriendlyErrorMessage(err));
    } finally {
      setRecapGenerating(false);
    }
  };

  // ---- Deep links ---------------------------------------------------------------------------
  useEffect(() => {
    const target = hash.replace(/^#/, '');
    if (!DEEP_LINK_IDS.includes(target)) return;
    // A participant-only target is missing for guests: land on the hub instead.
    const element = document.getElementById(target) ?? document.getElementById('after-this-event');
    if (element && typeof element.scrollIntoView === 'function') {
      element.scrollIntoView({ behavior: 'auto', block: 'start' });
    }
  }, [hash, programLoading, photosState, isParticipant]);

  // ---- Rows ---------------------------------------------------------------------------------
  const eventIdPath = encodeURIComponent(event.id);

  const participationRows: ReactNode[] = [];
  if (isParticipant) {
    const feedbackHref = `/events/${eventIdPath}?tab=feedback`;

    if (confirmedAttendee) {
      let status: ReactNode;
      let action: ReactNode = null;
      if (!canAccessFeedback) {
        status = 'Feedback opens when the event ends.';
      } else if (feedbackError) {
        status = 'Could not load feedback status.';
        action = (
          <Button
            type="button"
            variant="outline"
            className="ui-touch-target"
            loading={feedbackLoading}
            onClick={() => void loadFeedbackState()}
          >
            Retry
          </Button>
        );
      } else if (!feedbackState) {
        status = 'Checking feedback status…';
      } else {
        const closesLabel = formatReadableDateTime(feedbackState.closes_at);
        const submitted = Boolean(feedbackState.event_feedback);
        const closedByTime = Date.parse(feedbackState.closes_at) <= nowMs;
        const reason = feedbackState.unavailable_reason ?? '';
        if (feedbackState.can_submit && !closedByTime) {
          status = submitted ? (
            <>
              <strong className="font-semibold text-text-strong">Submitted</strong> · Editable until {closesLabel}
            </>
          ) : (
            <>Open until {closesLabel}</>
          );
          action = (
            <Button asChild variant={submitted ? 'outline' : 'primary'} className="ui-touch-target">
              <Link to={feedbackHref}>{submitted ? 'Edit feedback' : 'Submit feedback'}</Link>
            </Button>
          );
        } else if (closedByTime || FEEDBACK_CLOSED_REASONS.has(reason)) {
          status = <strong className="font-semibold text-text-strong">Feedback closed</strong>;
          action = submitted ? (
            <Button asChild variant="outline" className="ui-touch-target">
              <Link to={feedbackHref}>View feedback</Link>
            </Button>
          ) : null;
        } else if (reason === 'attendance_required_for_feedback') {
          status = 'Feedback requires a recorded check-in.';
        } else if (reason === 'event_not_ended') {
          status = 'Feedback opens when the event ends.';
        } else {
          status = 'Feedback is not available for your registration.';
        }
      }
      participationRows.push(
        <HubRow
          key="feedback"
          id="feedback"
          icon={MessageSquare}
          titleAs="h4"
          title="Event feedback"
          description="Share your experience with the organizers."
          status={status}
          actions={action}
        />,
      );
    }

    if (approvedSpeaker?.submission_id) {
      participationRows.push(
        <HubRow
          key="talk-feedback"
          id={confirmedAttendee ? 'talk-feedback' : 'feedback'}
          icon={Mic}
          titleAs="h4"
          title="Talk feedback"
          description="See anonymous ratings and comments on your talk."
          actions={
            <Button asChild variant="outline" className="ui-touch-target">
              <Link to={`/me/submissions/${encodeURIComponent(approvedSpeaker.submission_id)}`}>
                View talk feedback
              </Link>
            </Button>
          }
        />,
      );
    }

    // Attendance certificates need a recorded check-in; speaker certificates need an approved talk.
    const certificates: { key: string; label: string; to: string }[] = [];
    if (isCompleted) {
      const dual = Boolean(confirmedAttendee?.checked_in && approvedSpeaker);
      if (confirmedAttendee?.checked_in) {
        certificates.push({
          key: 'attendee',
          label: dual ? 'Download attendance certificate' : 'Download certificate',
          to: `/me/participations/${encodeURIComponent(confirmedAttendee.participation_id)}/certificate`,
        });
      }
      if (approvedSpeaker) {
        certificates.push({
          key: 'speaker',
          label: dual ? 'Download speaker certificate' : 'Download certificate',
          to: `/me/participations/${encodeURIComponent(approvedSpeaker.participation_id)}/certificate`,
        });
      }
    }
    participationRows.push(
      <HubRow
        key="certificate"
        id="certificate"
        icon={Award}
        titleAs="h4"
        title="Certificate"
        description="Access your attendance or speaker certificate."
        status={
          !isCompleted ? (
            <strong className="font-semibold text-text-strong">Certificate not yet available</strong>
          ) : certificates.length === 0 ? (
            'Only attendees who checked in at the event receive a certificate.'
          ) : null
        }
        actions={
          certificates.length > 0
            ? certificates.map((cert) => (
                <Button key={cert.key} asChild variant="outline" className="ui-touch-target">
                  <Link to={cert.to}>{cert.label}</Link>
                </Button>
              ))
            : null
        }
      />,
    );

    let recapStatus: ReactNode = null;
    let recapAction: ReactNode = null;
    const notYetAvailable = (
      <strong className="font-semibold text-text-strong">Personal recap is not yet available</strong>
    );
    if (!isCompleted) {
      recapStatus = notYetAvailable;
    } else if (recapLoadState === 'loading' && !recap) {
      recapStatus = 'Checking your recap…';
    } else if (recapLoadState === 'error') {
      recapStatus = 'Could not load your personal recap.';
      recapAction = (
        <Button type="button" variant="outline" className="ui-touch-target" onClick={() => void loadPersonalRecap()}>
          Retry
        </Button>
      );
    } else if (!recap) {
      recapStatus = recapGenerateError ? 'Could not create your recap. Try again.' : notYetAvailable;
      recapAction = (
        <Button
          type="button"
          variant="outline"
          className="ui-touch-target"
          loading={recapGenerating}
          disabled={recapGenerating}
          onClick={() => void handleGenerateRecap()}
        >
          Create recap
        </Button>
      );
    } else {
      recapAction = (
        <Button
          type="button"
          variant="outline"
          className="ui-touch-target"
          aria-expanded={recapOpen}
          aria-controls="after-event-personal-recap-content"
          onClick={() => setRecapOpen((open) => !open)}
        >
          {recapOpen ? 'Hide recap' : 'View recap'}
        </Button>
      );
    }
    participationRows.push(
      <HubRow
        key="personal-recap"
        id="personal-recap"
        icon={Sparkles}
        titleAs="h4"
        title="Personal recap"
        description="Revisit your event experience."
        status={recapStatus}
        actions={recapAction}
        expanded={
          recap
            ? {
                id: 'after-event-personal-recap-content',
                open: recapOpen,
                content: (
                  <PersonalRecapDetails
                    recap={recap}
                    refreshing={recapGenerating}
                    refreshError={recapGenerateError}
                    onRefresh={() => void handleGenerateRecap()}
                    onShare={() =>
                      setShareCardPayload({
                        type: 'event_recap',
                        eventId: event.id,
                        eventTitle: recap.event_title || event.title,
                        eventStartsAt: event.starts_at,
                        eventEndsAt: event.ends_at,
                        recipientName: user?.name ?? null,
                        roleSummary: recap.summary.role_summary,
                        checkedIn: recap.summary.checked_in,
                        questionsAskedCount: recap.summary.questions_asked_count,
                        talks: recap.summary.talks.map((t) => ({ topicTitle: t.topic_title, role: t.role })),
                        badgesEarnedCount: recap.summary.badges_earned.length,
                        eventUrl: `/events/${eventIdPath}`,
                        certificateCode: recap.summary.certificate_code,
                        certificateVerifyUrl: recap.summary.certificate_code
                          ? `/certificates/${encodeURIComponent(recap.summary.certificate_code)}`
                          : null,
                      })
                    }
                  />
                ),
              }
            : undefined
        }
      />,
    );
  }

  return (
    <section
      id="after-this-event"
      aria-labelledby="after-this-event-heading"
      data-slot="after-this-event"
      className="ui-flex ui-flex-col ui-gap-6 rounded-md border border-solid border-border-hairline bg-surface-base p-6 sm:p-7"
    >
      <h2 id="after-this-event-heading" className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong">
        After this event
      </h2>

      <div id="materials" data-slot="after-event-materials" className="ui-flex ui-flex-col ui-gap-3">
        <h3 className="ui-m-0 text-base font-semibold text-text-strong">Event materials</h3>

        {slideDownloadError ? <Alert tone="destructive">{slideDownloadError}</Alert> : null}
        {programError ? (
          <Alert
            tone="destructive"
            title="Could not load session materials"
            action={
              <Button size="sm" variant="secondary" onClick={onRetryProgram}>
                Retry
              </Button>
            }
          >
            {programError}
          </Alert>
        ) : null}

        {materialRows.length > 0 ? (
          <ul className="ui-m-0 list-none divide-y divide-border-hairline p-0" data-slot="after-event-materials-list">
            {materialRows}
          </ul>
        ) : null}
        {programPending ? <LoadingState label="Loading event materials…" /> : null}

        <EventPhotoGallerySection
          eventId={event.id}
          eventTitle={event.title}
          onAvailabilityChange={handlePhotosAvailability}
        />

        {showMaterialsEmpty ? (
          <p className="ui-m-0 ui-text-sm text-text-muted" data-slot="after-event-materials-empty">
            Slides, recordings, photos and event recap will appear here once published.
          </p>
        ) : null}
        {materialsSettled ? (
          <Link
            to={`/resources?event_id=${eventIdPath}`}
            className="ui-inline-flex min-h-control-sm w-fit ui-items-center ui-text-sm font-medium text-text-strong underline underline-offset-4 hover:text-text-default"
          >
            Browse resource library
          </Link>
        ) : null}
      </div>

      {participationRows.length > 0 ? (
        <div
          data-slot="after-event-participation"
          className="ui-flex ui-flex-col ui-gap-1 border-0 border-t border-solid border-border-hairline pt-6"
        >
          <h3 className="ui-m-0 text-base font-semibold text-text-strong">Your participation</h3>
          <ul className="ui-m-0 list-none divide-y divide-border-hairline p-0">{participationRows}</ul>
        </div>
      ) : null}

      <ShareCardDialog
        open={shareCardPayload !== null}
        onClose={() => setShareCardPayload(null)}
        payload={shareCardPayload}
      />
    </section>
  );
}

function PersonalRecapDetails({
  recap,
  refreshing,
  refreshError,
  onRefresh,
  onShare,
}: {
  recap: UserEventRecapView;
  refreshing: boolean;
  refreshError: string | null;
  onRefresh: () => void;
  onShare: () => void;
}) {
  const { summary } = recap;
  return (
    <div className="ui-flex ui-flex-col ui-gap-4 rounded-md bg-surface-muted p-4" data-slot="personal-recap-details">
      <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
        <Badge tone="outline">{summary.role_summary}</Badge>
        <span className="ui-text-xs text-text-muted">Updated {formatReadableDateTime(recap.generated_at)}</span>
      </div>

      <dl className="ui-m-0 grid grid-cols-1 ui-gap-3 sm:grid-cols-2">
        <div>
          <dt className="ui-text-xs text-text-muted">Attendance</dt>
          <dd className="ui-m-0 ui-text-sm font-semibold text-text-strong">
            {summary.checked_in
              ? summary.checked_in_at
                ? `Checked in ${formatReadableDateTime(summary.checked_in_at)}`
                : 'Checked in'
              : 'Not checked in'}
          </dd>
        </div>
        <div>
          <dt className="ui-text-xs text-text-muted">Q&amp;A activity</dt>
          <dd className="ui-m-0 ui-text-sm font-semibold text-text-strong">
            {summary.questions_asked_count} {summary.questions_asked_count === 1 ? 'question' : 'questions'} asked
          </dd>
        </div>
        <div>
          <dt className="ui-text-xs text-text-muted">Feedback</dt>
          <dd className="ui-m-0 ui-text-sm font-semibold text-text-strong">
            {summary.feedback_submitted ? 'Submitted' : 'Not yet submitted'}
          </dd>
        </div>
        {summary.certificate_code ? (
          <div>
            <dt className="ui-text-xs text-text-muted">Certificate</dt>
            <dd className="ui-m-0 ui-text-sm">
              <Link
                to={`/certificates/${encodeURIComponent(summary.certificate_code)}`}
                className="font-mono font-semibold text-text-strong underline underline-offset-4"
              >
                {summary.certificate_code}
              </Link>
            </dd>
          </div>
        ) : null}
      </dl>

      {summary.talks.length > 0 ? (
        <div className="ui-flex ui-flex-col ui-gap-2">
          <p className="ui-m-0 ui-text-xs text-text-muted">Your sessions</p>
          <ul className="ui-m-0 list-none ui-flex ui-flex-col ui-gap-2 p-0">
            {summary.talks.map((talk) => (
              <li key={talk.id} className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 ui-text-sm">
                <span className="font-medium text-text-strong">{talk.topic_title}</span>
                <Badge tone="neutral">{talk.role === 'co_speaker' ? 'Co-speaker' : talk.role === 'speaker' ? 'Speaker' : talk.role}</Badge>
              </li>
            ))}
          </ul>
        </div>
      ) : null}

      {summary.badges_earned.length > 0 ? (
        <div className="ui-flex ui-flex-col ui-gap-2">
          <p className="ui-m-0 ui-text-xs text-text-muted">Badges earned</p>
          <div className="ui-flex ui-flex-wrap ui-gap-2">
            {summary.badges_earned.map((badge) => (
              <Badge key={badge.slug} tone="outline">
                {badge.name}
              </Badge>
            ))}
          </div>
        </div>
      ) : null}

      {refreshError ? <Alert tone="destructive">{refreshError}</Alert> : null}
      <div className="ui-flex ui-flex-wrap ui-gap-2">
        <Button type="button" variant="outline" className="ui-touch-target" onClick={onShare}>
          Share recap card
        </Button>
        <Button
          type="button"
          variant="outline"
          className="ui-touch-target"
          loading={refreshing}
          disabled={refreshing}
          onClick={onRefresh}
        >
          Refresh recap
        </Button>
      </div>
    </div>
  );
}

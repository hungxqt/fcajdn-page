import { useRef, type ReactNode } from 'react';
import { Link } from 'react-router-dom';
import { CalendarPlus, ExternalLink, LoaderCircle, Mic, Ticket } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge } from '../ui/Card';
import { EventActionCard } from './EventActionCard';
import { APPLICATION_REVIEW_NOTICE, APPLY_TO_ATTEND, type ParticipationAction } from './attendeeApplicationCopy';
import { useFitsInViewport } from '../../hooks/useFitsInViewport';
import { loginPath } from '../../lib/redirect';
import { formatDateAtTime } from '../../lib/eventFormat';
import { visibleOnlineUrl } from '../../lib/onlineAccess';
import type { CalendarAction, EventTimeline } from '../../lib/eventLifecycle';
import {
  reconfirmationBadgeTone,
  reconfirmationStatusLabel,
  registrationStatusBadgeTone,
  submissionStatusBadgeTone,
  submissionStatusLabel,
} from '../../lib/format';
import { ATTENDEE_TONE_KEY, attendeeDescription, attendeeLabel, type AttendeeKind } from '../../lib/myEvents';
import type {
  EventView,
  RegistrationView,
  UserView,
  ViewerParticipationView,
  ViewerRestrictionView,
} from '../../types/api';

/** One participation status (registration or speaker proposal) without a nested card. */
function StatusBlock({ icon: Icon, title, children }: { icon: typeof Ticket; title: string; children: ReactNode }) {
  return (
    <div className="ui-flex ui-flex-col ui-gap-3" data-slot="participation-status">
      <h3 className="ui-m-0 ui-flex ui-items-center ui-gap-2 text-sm font-semibold text-text-strong">
        <Icon className="size-ext-16 text-text-muted" aria-hidden="true" />
        {title}
      </h3>
      {children}
    </div>
  );
}

/** Supporting action: lighter than the outline button used for the speaker proposal. */
function CalendarButton({ action, busy, onClick }: { action: Exclude<CalendarAction, null>; busy: boolean; onClick: () => void }) {
  const label = action === 'update' ? 'Update your calendar' : 'Add to calendar';
  // Like `Button` with `loading`: stays focusable and ignores clicks while the file downloads.
  return (
    <button
      type="button"
      onClick={() => {
        if (!busy) onClick();
      }}
      aria-disabled={busy || undefined}
      aria-busy={busy || undefined}
      aria-label={`${label} (downloads an .ics file)`}
      className="ui-inline-flex ui-touch-target ui-items-center ui-justify-center ui-gap-2 self-center rounded-lg border-0 bg-transparent px-4 font-sans text-sm font-medium text-text-strong underline-offset-4 transition-colors duration-instant hover:bg-surface-muted hover:underline focus-visible:shadow-focus focus-visible:outline-hidden active:bg-surface-hover aria-disabled:cursor-not-allowed aria-disabled:opacity-50 motion-reduce:transition-none"
      data-slot="calendar-action"
    >
      {busy ? (
        <LoaderCircle className="size-ext-16 animate-spin motion-reduce:animate-none" aria-hidden="true" />
      ) : (
        <CalendarPlus className="size-ext-16" aria-hidden="true" />
      )}
      {label}
    </button>
  );
}

export function EventParticipationSidebar({
  event, timeline, user, locationPathWithSearch, calendar, downloadingIcs, canCancel,
  canAttend, canSpeak, actionBusy, attendee, speaker, lastClosedReg, checkedIn,
  isRestricted, viewerRestriction, reconfirmStatus, canReconfirm, reconfirmationDeadlineAt,
  actionError, actionSuccess,
  onDownloadIcs, onOpenApplyModal, onCancelAttendee, onConfirmSeat, onReleaseSeat,
  observedAction, onActionElement,
}: {
  event: EventView;
  timeline: EventTimeline;
  user: UserView | null;
  locationPathWithSearch: string;
  calendar: CalendarAction;
  downloadingIcs: boolean;
  /** Published, not started yet and not checked in (UX-01, BUG-03). */
  canCancel: boolean;
  canAttend: boolean;
  canSpeak: boolean;
  actionBusy: boolean;
  attendee: AttendeeKind | null;
  checkedIn?: boolean;
  speaker: ViewerParticipationView | null;
  lastClosedReg: RegistrationView | null;
  isRestricted?: boolean;
  viewerRestriction?: ViewerRestrictionView | null;
  reconfirmStatus?: string | null;
  canReconfirm?: boolean;
  reconfirmationDeadlineAt?: string | null;
  /** Result of the last registration, cancellation or calendar action, shown above the actions. */
  actionError?: string | null;
  actionSuccess?: string | null;
  onDownloadIcs: () => void;
  onOpenApplyModal: () => void;
  onCancelAttendee: () => void;
  onConfirmSeat?: () => void;
  onReleaseSeat?: () => void;
  /** The action the mobile bar repeats; its element is reported so the bar hides while it is in view. */
  observedAction?: ParticipationAction;
  onActionElement?: (element: HTMLElement | null) => void;
}) {
  const asideRef = useRef<HTMLElement | null>(null);
  // Sticky only while the whole card fits, so its last actions are never out of reach.
  const fitsViewport = useFitsInViewport(asideRef);
  const finished = timeline.ended || timeline.phase === 'cancelled';
  // An approved speaker's ticket replaces any attendee registration (the backend refuses attendee applications, CR-S11).
  const wasConverted = lastClosedReg?.closed_reason === 'converted_to_speaker';
  const speakerActive = speaker?.status === 'approved';
  const restricted = Boolean(
    isRestricted ??
      event.viewer?.self_service_restricted ??
      (attendee === 'revoked' ||
        speaker?.status === 'revoked' ||
        lastClosedReg?.status === 'revoked'),
  );
  const resolvedRestriction = viewerRestriction ?? event.viewer?.restriction ?? null;
  const attendeeCanReapply = !restricted && !speakerActive && canAttend;
  const speakerCanSubmit =
    !restricted &&
    canSpeak &&
    (!speaker || !['pending', 'revision_requested', 'approved'].includes(speaker.status));
  const ticketPath = `/me/events/${encodeURIComponent(event.id)}#ticket`;
  const applyPath = `/events/${encodeURIComponent(event.id)}/apply`;
  const speakerDeadline = event.speaker_application_window.closes_at;

  const actions: ReactNode[] = [];
  const actionRef = (kind: ParticipationAction) => (observedAction === kind ? onActionElement : undefined);
  const reviewNotice = <p className="ui-m-0 text-sm text-text-muted">{APPLICATION_REVIEW_NOTICE}</p>;

  if (actionError) actions.push(<Alert key="action-error" tone="destructive">{actionError}</Alert>);
  if (actionSuccess) actions.push(<Alert key="action-success" tone="success">{actionSuccess}</Alert>);

  if (user && restricted && attendee !== 'revoked') {
    actions.push(
      <Alert key="restriction" tone="destructive">
        <p className="ui-m-0">
          Your participation access for this event was revoked by an organizer. Attendee registration and speaker proposals are blocked.
        </p>
        {resolvedRestriction?.reason ? (
          <p className="ui-m-0 mt-1 text-xs">Reason: {resolvedRestriction.reason}</p>
        ) : null}
      </Alert>,
    );
  }

  if (attendee) {
    const pendingReconfirm = !finished && attendee === 'registered' && canReconfirm && reconfirmStatus === 'pending';
    actions.push(
      <StatusBlock key="attendee" icon={Ticket} title="Attendee application">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          <Badge tone={registrationStatusBadgeTone(ATTENDEE_TONE_KEY[attendee])}>{checkedIn && attendee === 'registered' ? 'Checked in' : attendeeLabel(attendee)}</Badge>
          {attendee === 'registered' && reconfirmStatus && reconfirmStatus !== 'not_requested' ? (
            <Badge tone={reconfirmationBadgeTone(reconfirmStatus)}>{reconfirmationStatusLabel(reconfirmStatus)}</Badge>
          ) : null}
        </div>
        {pendingReconfirm ? (
          <>
            <p className="ui-m-0 text-sm text-text-muted">
              {reconfirmationDeadlineAt
                ? `Confirm by ${formatDateAtTime(reconfirmationDeadlineAt)} to keep your seat, or release it if you cannot attend.`
                : 'Let the organizers know if you still plan to attend, or release your seat for someone waiting.'}
            </p>
            <div className="ui-flex ui-flex-col ui-gap-2">
              {onConfirmSeat ? <Button size="lg" loading={actionBusy} onClick={onConfirmSeat}>Confirm my seat</Button> : null}
              {onReleaseSeat ? <Button variant="destructive-outline" disabled={actionBusy} onClick={onReleaseSeat}>Release my seat</Button> : null}
            </div>
          </>
        ) : null}
        {attendee === 'registered' ? (
          finished ? null : (
            <Button asChild variant={pendingReconfirm ? 'outline' : 'primary'} size="lg">
              <Link ref={actionRef('attendee-ticket')} to={ticketPath}>View ticket</Link>
            </Button>
          )
        ) : attendee === 'revoked' ? (
          <Alert tone="destructive">
            <p className="ui-m-0">{attendeeDescription(attendee)}</p>
            {restricted ? (
              <p className="ui-m-0 mt-1 text-xs">
                Attendee registration, speaker proposals and co-speaker invitations stay blocked unless a Global Admin lifts the restriction.
              </p>
            ) : null}
          </Alert>
        ) : attendee === 'not_selected' ? (
          attendeeCanReapply ? (
            <>
              <p className="ui-m-0 text-sm text-text-muted">Your previous application was not selected. You can apply again.</p>
              <Button ref={actionRef('attendee')} size="lg" loading={actionBusy} onClick={onOpenApplyModal}>Apply again</Button>
              {reviewNotice}
            </>
          ) : !speakerActive && !restricted ? (
            <p className="ui-m-0 text-sm text-text-muted">Your application was not selected. Contact the organizers if you have questions.</p>
          ) : null
        ) : (
          <p className="ui-m-0 text-sm text-text-muted">{attendeeDescription(attendee)}</p>
        )}
        {canCancel && (attendee === 'pending' || attendee === 'registered') ? (
          <Button variant="destructive-outline" disabled={actionBusy} onClick={onCancelAttendee}>
            {attendee === 'registered' ? 'Cancel registration' : 'Withdraw application'}
          </Button>
        ) : null}
      </StatusBlock>,
    );
  }

  if (speaker) {
    actions.push(
      <StatusBlock key="speaker" icon={Mic} title="Speaker proposal">
        <div>
          <Badge tone={submissionStatusBadgeTone(speaker.status)}>{submissionStatusLabel(speaker.effective_status || speaker.status)}</Badge>
        </div>
        {speaker.status === 'rejected' ? (
          <p className="ui-m-0 text-sm text-text-muted">
            {speakerCanSubmit
              ? 'Your previous proposal was not selected. You can submit a new one while proposals are open.'
              : 'Your previous proposal was not selected.'}
          </p>
        ) : null}
        {speaker.submission_id ? (
          <Button asChild variant="outline">
            <Link ref={speakerActive && !finished ? actionRef('speaker-ticket') : undefined} to={`/me/submissions/${encodeURIComponent(speaker.submission_id)}`}>
              {speaker.status === 'approved' && !finished ? 'View speaker ticket' : 'View proposal'}
            </Link>
          </Button>
        ) : null}
      </StatusBlock>,
    );
  }

  if (user && !attendee && speakerActive && !finished) {
    actions.push(
      <p key="speaker-replaces" className="ui-m-0 text-sm text-text-muted">
        You are speaking at this event. Your speaker ticket replaces an attendee registration.
      </p>,
    );
  }

  // During the live window the joining link becomes the main action for allowed viewers.
  const joinHref = timeline.liveWindowOpen ? visibleOnlineUrl(event) : null;
  if (joinHref) {
    actions.push(
      <Button key="join-online" asChild size="lg" variant={attendee === 'registered' && event.location.type === 'hybrid' ? 'outline' : 'primary'}>
        <a ref={actionRef('join-online')} href={joinHref} target="_blank" rel="noopener noreferrer">
          Join online
          <ExternalLink className="size-ext-16" aria-hidden="true" />
        </a>
      </Button>,
    );
  }

  // `canAttend` and `canSpeak` already carry the registration and proposal windows.
  if (!attendee && !speakerActive && !restricted && canAttend) {
    if (user) {
      actions.push(
        <div key="register" className="ui-flex ui-flex-col ui-gap-3">
          {lastClosedReg?.status === 'rejected' ? (
            <p className="ui-m-0 text-sm text-text-muted">Your previous application was not selected. You can apply again.</p>
          ) : lastClosedReg && !wasConverted ? (
            <p className="ui-m-0 text-sm text-text-muted">Your previous application was withdrawn. You can apply again.</p>
          ) : null}
          <Button ref={actionRef('attendee')} size="lg" loading={actionBusy} onClick={onOpenApplyModal}>
            {lastClosedReg && !wasConverted ? 'Apply again' : APPLY_TO_ATTEND}
          </Button>
          {reviewNotice}
        </div>,
      );
    } else {
      actions.push(
        <div key="register" className="ui-flex ui-flex-col ui-gap-3">
          <Button asChild size="lg">
            <Link ref={actionRef('attendee')} to={loginPath(locationPathWithSearch)}>{APPLY_TO_ATTEND}</Link>
          </Button>
          {reviewNotice}
        </div>,
      );
    }
  }

  if (!finished && user && !attendee && !speakerActive && !restricted && lastClosedReg?.status === 'rejected' && !canAttend) {
    actions.push(
      <p key="rejected-closed" className="ui-m-0 text-sm text-text-muted">
        Your application was not selected. Contact the organizers if you have questions.
      </p>,
    );
  }

  if (speakerCanSubmit) {
    actions.push(
      <div key="speaker-cta" className="ui-flex ui-flex-col ui-gap-1">
        <Button variant="outline" asChild>
          <Link ref={actionRef('speaker')} to={user ? applyPath : loginPath(applyPath)}>
            {speaker?.status === 'rejected' || speaker?.status === 'withdrawn' ? 'Submit a new speaker proposal' : 'Submit a speaker proposal'}
          </Link>
        </Button>
        {speakerDeadline ? (
          <p className="ui-m-0 text-center text-xs text-text-muted">Proposals close {formatDateAtTime(speakerDeadline)}</p>
        ) : null}
      </div>,
    );
  }

  if (calendar) {
    actions.push(<CalendarButton key="calendar" action={calendar} busy={downloadingIcs} onClick={onDownloadIcs} />);
  }

  return (
    <aside
      ref={asideRef}
      aria-labelledby="event-action-card-title"
      className="event-detail-sidebar"
      data-slot="event-detail-sidebar"
      data-sticky={fitsViewport ? 'true' : 'false'}
    >
      <EventActionCard event={event} timeline={timeline}>
        {actions.length > 0 ? actions : null}
      </EventActionCard>
    </aside>
  );
}

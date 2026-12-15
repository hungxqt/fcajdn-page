import type { ReactNode } from 'react';
import { Link } from 'react-router-dom';
import { Calendar, Mic, Ticket } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EventActionCard } from './EventActionCard';
import { APPLICATION_REVIEW_NOTICE, APPLY_TO_ATTEND, type ParticipationAction } from './attendeeApplicationCopy';
import { loginPath } from '../../lib/redirect';
import {
  formatEventDateTime,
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

export function EventParticipationSidebar({
  event, user, locationPathWithSearch, canExportIcs, downloadingIcs, canCancel,
  canAttend, canSpeak, actionBusy, attendee, speaker, lastClosedReg, checkedIn,
  isRestricted, viewerRestriction, reconfirmStatus, canReconfirm, reconfirmationDeadlineAt,
  onDownloadIcs, onOpenApplyModal, onCancelAttendee, onConfirmSeat, onReleaseSeat,
  observedAction, onActionElement,
}: {
  event: EventView;
  user: UserView | null;
  locationPathWithSearch: string;
  canExportIcs: boolean;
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
  onDownloadIcs: () => void;
  onOpenApplyModal: () => void;
  onCancelAttendee: () => void;
  onConfirmSeat?: () => void;
  onReleaseSeat?: () => void;
  observedAction?: ParticipationAction;
  onActionElement?: (element: HTMLElement | null) => void;
}) {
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

  const actionRef = (kind: ParticipationAction) => observedAction === kind ? onActionElement : undefined;
  const reviewNotice = <p className="ui-m-0 text-sm text-text-muted">{APPLICATION_REVIEW_NOTICE}</p>;

  const attendeeCard = attendee ? <Card compact className="ui-flex ui-flex-col ui-gap-3">
    <h3 className="ui-m-0 ui-flex ui-items-center ui-gap-2 font-semibold"><Ticket className="size-ext-16" aria-hidden="true" />Attendee application</h3>
    <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
      <Badge tone={registrationStatusBadgeTone(ATTENDEE_TONE_KEY[attendee])}>{checkedIn && attendee === 'registered' ? 'Checked in' : attendeeLabel(attendee)}</Badge>
      {attendee === 'registered' && reconfirmStatus && reconfirmStatus !== 'not_requested' ? (
        <Badge tone={reconfirmationBadgeTone(reconfirmStatus)}>
          {reconfirmationStatusLabel(reconfirmStatus)}
        </Badge>
      ) : null}
    </div>
    {attendee === 'registered' && canReconfirm && reconfirmStatus === 'pending' ? (
      <Alert tone={reconfirmationDeadlineAt ? 'warning' : 'info'} title="Confirm attendance">
        <p className="ui-m-0">
          {reconfirmationDeadlineAt
            ? `Confirm by ${formatEventDateTime(reconfirmationDeadlineAt)} (GMT+7) to keep your seat, or release it if you cannot attend.`
            : 'Let the organizers know if you still plan to attend, or release your seat for someone waiting.'}
        </p>
      </Alert>
    ) : null}
    {attendee === 'registered' && canReconfirm && reconfirmStatus === 'pending' ? (
      <div className="ui-flex ui-flex-col ui-gap-2">
        {onConfirmSeat ? (
          <Button size="lg" loading={actionBusy} onClick={onConfirmSeat}>Confirm my seat</Button>
        ) : null}
        {onReleaseSeat ? (
          <Button variant="destructive-outline" disabled={actionBusy} onClick={onReleaseSeat}>Release my seat</Button>
        ) : null}
      </div>
    ) : null}
    {attendee === 'registered' ? (
      <Button asChild><Link ref={actionRef('attendee-ticket')} to={`/me/events/${encodeURIComponent(event.id)}#ticket`}>View ticket</Link></Button>
    ) : attendee === 'revoked' ? (
      <Alert tone="destructive">
        <p className="ui-m-0">
          {attendeeDescription(attendee)}
        </p>
        {restricted ? (
          <p className="ui-m-0 mt-1 text-xs">
            Self-service attendee registration, speaker proposals, and co-speaker invitations remain blocked unless a Global Admin lifts the restriction.
          </p>
        ) : null}
      </Alert>
    ) : attendee === 'not_selected' ? (
      attendeeCanReapply ? (
        <>
          <Alert tone="info">Your previous application was not selected. You can apply again.</Alert>
          <Button ref={actionRef('attendee')} size="lg" loading={actionBusy} onClick={onOpenApplyModal}>Apply again</Button>
          {reviewNotice}
        </>
      ) : !speakerActive && !restricted ? (
        <Alert tone="destructive">Your application was not selected. Contact the organizers if you have questions.</Alert>
      ) : null
    ) : (
      <p className="ui-m-0 text-sm text-text-muted">{attendeeDescription(attendee)}</p>
    )}
    {canCancel && (attendee === 'pending' || attendee === 'registered') ? <Button variant="destructive-outline" disabled={actionBusy} onClick={onCancelAttendee}>{attendee === 'registered' ? 'Cancel registration' : 'Withdraw application'}</Button> : null}
  </Card> : null;
  const speakerCard = speaker ? <Card compact className="ui-flex ui-flex-col ui-gap-3">
    <h3 className="ui-m-0 ui-flex ui-items-center ui-gap-2 font-semibold"><Mic className="size-ext-16" aria-hidden="true" />Speaker proposal</h3>
    <Badge tone={submissionStatusBadgeTone(speaker.status)}>{submissionStatusLabel(speaker.effective_status || speaker.status)}</Badge>
    {speaker.status === 'rejected' ? (
      <p className="ui-m-0 text-sm text-text-muted">
        {speakerCanSubmit
          ? 'Your previous speaker proposal was not selected. You can submit a new proposal while the proposal window is open.'
          : 'Your previous speaker proposal was not selected.'}
      </p>
    ) : null}
    {speaker.submission_id ? <Button asChild variant="outline"><Link ref={speakerActive ? actionRef('speaker-ticket') : undefined} to={`/me/submissions/${speaker.submission_id}`}>{speaker.status === 'approved' ? 'View speaker ticket' : 'View proposal'}</Link></Button> : null}
  </Card> : null;
  const isCompleted = event.status === 'completed';
  const showCrossRoleRestrictionBanner = Boolean(user && restricted && attendee !== 'revoked');
  const actions: ReactNode[] = [];
  if (!user && !isCompleted) {
    actions.push(
      <div key="sign-in" className="ui-flex ui-flex-col ui-gap-2">
        <Button asChild>
          <Link ref={actionRef(canAttend ? 'attendee' : 'speaker')} to={loginPath(locationPathWithSearch)}>
            {canAttend ? APPLY_TO_ATTEND : 'Sign in to participate'}
          </Link>
        </Button>
        {canAttend ? reviewNotice : null}
      </div>,
    );
  }
  if (attendeeCard) actions.push(<div key="attendee-card">{attendeeCard}</div>);
  if (speakerCard) actions.push(<div key="speaker-card">{speakerCard}</div>);
  if (showCrossRoleRestrictionBanner) {
    actions.push(
      <Alert key="restriction" tone="destructive">
        <p className="ui-m-0">
          Your participation access for this event was revoked by an organizer. Self-service attendee registration and speaker proposals are blocked across sessions for this event.
        </p>
        {resolvedRestriction?.reason ? (
          <p className="ui-m-0 mt-1 text-xs">Reason: {resolvedRestriction.reason}</p>
        ) : null}
      </Alert>,
    );
  }
  if (user && !attendee && speakerActive) {
    actions.push(
      <Alert key="speaker-replaces" tone="info">You are speaking at this event. Your speaker ticket replaces an attendee registration.</Alert>,
    );
  }
  if (!isCompleted && user && !attendee && !speakerActive && !restricted && canAttend) {
    actions.push(
      <div key="apply-attendee" className="ui-flex ui-flex-col ui-gap-3">
        {lastClosedReg?.status === 'rejected' ? (
          <Alert tone="info">Your previous application was not selected. You can apply again.</Alert>
        ) : lastClosedReg && !wasConverted ? (
          <Alert tone="info">Your previous application was withdrawn. You can apply again.</Alert>
        ) : null}
        <Button ref={actionRef('attendee')} size="lg" loading={actionBusy} onClick={onOpenApplyModal}>
          {lastClosedReg && !wasConverted ? 'Apply again' : APPLY_TO_ATTEND}
        </Button>
        {reviewNotice}
      </div>,
    );
  }
  if (!isCompleted && user && !attendee && !speakerActive && !restricted && lastClosedReg?.status === 'rejected' && !canAttend) {
    actions.push(
      <Alert key="rejected-closed" tone="destructive">Your application was not selected. Contact the organizers if you have questions.</Alert>,
    );
  }
  if (!isCompleted && user && (!attendee || attendee === 'not_selected') && !speakerActive && !restricted && !canAttend) {
    actions.push(
      <p key="attendee-closed" className="ui-m-0 text-sm text-text-muted">The attendee application window is closed.</p>,
    );
  }
  if (!isCompleted && user && speakerCanSubmit) {
    actions.push(
      <Button key="apply-speaker" variant="outline" asChild>
        <Link ref={actionRef('speaker')} to={`/events/${event.id}/apply`}>
          {speaker?.status === 'rejected' || speaker?.status === 'withdrawn' ? 'Submit a new speaker proposal' : 'Submit a speaker proposal'}
        </Link>
      </Button>,
    );
  }
  if (!isCompleted && user && (!speaker || speaker.status === 'rejected' || speaker.status === 'withdrawn') && !restricted && !canSpeak && event.speaker_application_window.enabled) {
    actions.push(
      <p key="speaker-closed" className="ui-m-0 text-sm text-text-muted">The speaker application window is closed.</p>,
    );
  }
  if (canExportIcs) {
    actions.push(
      <Button key="ics" variant="outline" size={isCompleted ? 'sm' : 'md'} loading={downloadingIcs} onClick={onDownloadIcs}>
        <Calendar className="size-ext-16" aria-hidden="true" />
        Add to calendar (.ics)
      </Button>,
    );
  }

  return <aside className="lg:sticky lg:top-[calc(var(--layout-header-height)+var(--spacing-7))]">
    <EventActionCard event={event}>
      {actions.length > 0 ? actions : null}
    </EventActionCard>
  </aside>;
}

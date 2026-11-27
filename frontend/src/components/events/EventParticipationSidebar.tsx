import { Link } from 'react-router-dom';
import { Calendar, Mic, Ticket } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EventActionCard } from './EventActionCard';
import { loginPath } from '../../lib/redirect';
import { registrationStatusBadgeTone, registrationStatusLabel, submissionStatusBadgeTone, submissionStatusLabel } from '../../lib/format';
import type {
  EventView,
  RegistrationView,
  UserView,
  ViewerParticipationView,
  ViewerRestrictionView,
} from '../../types/api';

export function EventParticipationSidebar({
  event, user, locationPathWithSearch, canExportIcs, downloadingIcs, canCancel,
  canAttend, canSpeak, actionBusy, attendee, speaker, lastClosedReg,
  isRestricted, viewerRestriction,
  onDownloadIcs, onOpenApplyModal, onCancelAttendee,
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
  attendee: ViewerParticipationView | null;
  speaker: ViewerParticipationView | null;
  lastClosedReg: RegistrationView | null;
  isRestricted?: boolean;
  viewerRestriction?: ViewerRestrictionView | null;
  onDownloadIcs: () => void;
  onOpenApplyModal: () => void;
  onCancelAttendee: () => void;
}) {
  // An approved speaker's ticket replaces any attendee registration (the backend refuses attendee applications, CR-S11).
  const wasConverted = lastClosedReg?.closed_reason === 'converted_to_speaker';
  const speakerActive = speaker?.status === 'approved';
  const restricted = Boolean(
    isRestricted ??
      event.viewer?.self_service_restricted ??
      (attendee?.status === 'revoked' ||
        speaker?.status === 'revoked' ||
        lastClosedReg?.status === 'revoked'),
  );
  const resolvedRestriction = viewerRestriction ?? event.viewer?.restriction ?? null;
  const attendeeCanReapply = !restricted && !speakerActive && canAttend;
  const speakerCanSubmit =
    !restricted &&
    canSpeak &&
    (!speaker || !['pending', 'revision_requested', 'approved'].includes(speaker.status));

  const attendeeCard = attendee ? <Card compact className="ui-flex ui-flex-col ui-gap-3">
    <h3 className="ui-m-0 ui-flex ui-items-center ui-gap-2 font-semibold"><Ticket className="size-ext-16" aria-hidden="true" />Attendee application</h3>
    <Badge tone={registrationStatusBadgeTone(attendee.effective_status || attendee.status)}>{registrationStatusLabel(attendee.effective_status || attendee.status)}</Badge>
    {attendee.status === 'registered' ? (
      <Button asChild><Link to={`/me/events/${encodeURIComponent(event.id)}#ticket`}>View ticket</Link></Button>
    ) : attendee.status === 'revoked' ? (
      <Alert tone="destructive">
        <p className="ui-m-0">
          Your registration was revoked by an organizer. You cannot apply again for this event.
        </p>
        {restricted ? (
          <p className="ui-m-0 mt-1 text-xs">
            Self-service attendee registration, speaker proposals, and co-speaker invitations remain blocked unless a Global Admin lifts the restriction.
          </p>
        ) : null}
      </Alert>
    ) : attendee.status === 'rejected' ? (
      attendeeCanReapply ? (
        <>
          <Alert tone="info">Your previous application was not selected. You can apply again.</Alert>
          <Button size="lg" loading={actionBusy} onClick={onOpenApplyModal}>Apply again</Button>
        </>
      ) : !speakerActive && !restricted ? (
        <Alert tone="destructive">Your application was not selected. Contact the organizers if you have questions.</Alert>
      ) : null
    ) : (
      <p className="ui-m-0 text-sm text-text-muted">Your application is waiting for an admin decision. It does not reserve a seat or provide a ticket.</p>
    )}
    {canCancel && ['pending', 'registered'].includes(attendee.status) ? <Button variant="destructive-outline" disabled={actionBusy} onClick={onCancelAttendee}>{attendee.status === 'registered' ? 'Cancel registration' : 'Withdraw application'}</Button> : null}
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
    {speaker.submission_id ? <Button asChild variant="outline"><Link to={`/me/submissions/${speaker.submission_id}`}>{speaker.status === 'approved' ? 'View speaker ticket' : 'View proposal'}</Link></Button> : null}
  </Card> : null;
  const showCrossRoleRestrictionBanner = Boolean(user && restricted && attendee?.status !== 'revoked');
  return <aside className="md:sticky md:top-[calc(var(--layout-header-height)+var(--spacing-7))]">
    <EventActionCard event={event}>
      {!user ? <Button asChild><Link to={loginPath(locationPathWithSearch)}>Sign in to participate</Link></Button> : null}
      {attendeeCard}
      {speakerCard}
      {showCrossRoleRestrictionBanner ? (
        <Alert tone="destructive">
          <p className="ui-m-0">
            Your participation access for this event was revoked by an organizer. Self-service attendee registration and speaker proposals are blocked across sessions for this event.
          </p>
          {resolvedRestriction?.reason ? (
            <p className="ui-m-0 mt-1 text-xs">Reason: {resolvedRestriction.reason}</p>
          ) : null}
        </Alert>
      ) : null}
      {user && !attendee && speakerActive ? <Alert tone="info">You are speaking at this event. Your speaker ticket replaces an attendee registration.</Alert> : null}
      {user && !attendee && !speakerActive && !restricted && canAttend ? <div className="ui-flex ui-flex-col ui-gap-3">{lastClosedReg?.status === 'rejected' ? <Alert tone="info">Your previous application was not selected. You can apply again.</Alert> : lastClosedReg && !wasConverted ? <Alert tone="info">Your previous application was withdrawn. You can apply again.</Alert> : null}<Button size="lg" loading={actionBusy} onClick={onOpenApplyModal}>{lastClosedReg && !wasConverted ? 'Apply again' : 'Register to attend'}</Button></div> : null}
      {user && !attendee && !speakerActive && !restricted && lastClosedReg?.status === 'rejected' && !canAttend ? <Alert tone="destructive">Your application was not selected. Contact the organizers if you have questions.</Alert> : null}
      {user && (!attendee || attendee.status === 'rejected') && !speakerActive && !restricted && !canAttend ? <p className="ui-m-0 text-sm text-text-muted">The attendee application window is closed.</p> : null}
      {user && speakerCanSubmit ? <Button variant="outline" asChild><Link to={`/events/${event.id}/apply`}>{speaker?.status === 'rejected' || speaker?.status === 'withdrawn' ? 'Submit a new speaker proposal' : 'Submit a speaker proposal'}</Link></Button> : null}
      {user && (!speaker || speaker.status === 'rejected' || speaker.status === 'withdrawn') && !restricted && !canSpeak && event.speaker_application_window.enabled ? <p className="ui-m-0 text-sm text-text-muted">The speaker application window is closed.</p> : null}
      {canExportIcs ? <Button variant="outline" loading={downloadingIcs} onClick={onDownloadIcs}><Calendar className="size-ext-16" aria-hidden="true" />Add to calendar (.ics)</Button> : null}
    </EventActionCard>
  </aside>;
}

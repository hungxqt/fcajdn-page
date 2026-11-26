import { Link } from 'react-router-dom';
import { Calendar, Mic, Ticket } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EventActionCard } from './EventActionCard';
import { loginPath } from '../../lib/redirect';
import { registrationStatusBadgeTone, registrationStatusLabel, submissionStatusBadgeTone, submissionStatusLabel } from '../../lib/format';
import type { EventView, RegistrationView, UserView, ViewerParticipationView } from '../../types/api';

export function EventParticipationSidebar({
  event, user, locationPathWithSearch, canExportIcs, downloadingIcs, canCancel,
  canAttend, canSpeak, actionBusy, attendee, speaker, lastClosedReg,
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
  onDownloadIcs: () => void;
  onOpenApplyModal: () => void;
  onCancelAttendee: () => void;
}) {
  // An approved speaker's ticket replaces any attendee registration (the backend refuses attendee applications, CR-S11).
  const wasConverted = lastClosedReg?.closed_reason === 'converted_to_speaker';
  const speakerActive = speaker?.status === 'approved';
  const attendeeCard = attendee ? <Card compact className="ui-flex ui-flex-col ui-gap-3">
    <h3 className="ui-m-0 ui-flex ui-items-center ui-gap-2 font-semibold"><Ticket className="size-ext-16" aria-hidden="true" />Attendee application</h3>
    <Badge tone={registrationStatusBadgeTone(attendee.effective_status || attendee.status)}>{registrationStatusLabel(attendee.effective_status || attendee.status)}</Badge>
    {attendee.status === 'registered' ? (
      <Button asChild><Link to={`/me/events/${encodeURIComponent(event.id)}#ticket`}>View ticket</Link></Button>
    ) : attendee.status === 'revoked' ? (
      <Alert tone="destructive">Your registration was revoked by an organizer. You cannot apply again for this event.</Alert>
    ) : attendee.status === 'rejected' ? (
      !speakerActive && canAttend ? (
        <>
          <Alert tone="info">Your previous application was not selected. You can apply again.</Alert>
          <Button size="lg" loading={actionBusy} onClick={onOpenApplyModal}>Apply again</Button>
        </>
      ) : !speakerActive ? (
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
    {speaker.submission_id ? <Button asChild variant="outline"><Link to={`/me/submissions/${speaker.submission_id}`}>{speaker.status === 'approved' ? 'View speaker ticket' : 'View proposal'}</Link></Button> : null}
  </Card> : null;
  return <aside className="md:sticky md:top-[calc(var(--layout-header-height)+var(--spacing-7))]">
    <EventActionCard event={event}>
      {!user ? <Button asChild><Link to={loginPath(locationPathWithSearch)}>Sign in to participate</Link></Button> : null}
      {attendeeCard}
      {speakerCard}
      {user && !attendee && speakerActive ? <Alert tone="info">You are speaking at this event. Your speaker ticket replaces an attendee registration.</Alert> : null}
      {user && !attendee && !speakerActive && lastClosedReg?.status === 'revoked' ? <Alert tone="destructive">Your registration was revoked by an organizer. You cannot apply again for this event.</Alert> : null}
      {user && !attendee && !speakerActive && lastClosedReg?.status !== 'revoked' && canAttend ? <div className="ui-flex ui-flex-col ui-gap-3">{lastClosedReg?.status === 'rejected' ? <Alert tone="info">Your previous application was not selected. You can apply again.</Alert> : lastClosedReg && !wasConverted ? <Alert tone="info">Your previous application was withdrawn. You can apply again.</Alert> : null}<Button size="lg" loading={actionBusy} onClick={onOpenApplyModal}>{lastClosedReg && !wasConverted ? 'Apply again' : 'Register to attend'}</Button></div> : null}
      {user && !attendee && !speakerActive && lastClosedReg?.status === 'rejected' && !canAttend ? <Alert tone="destructive">Your application was not selected. Contact the organizers if you have questions.</Alert> : null}
      {user && (!attendee || attendee.status === 'rejected') && !speakerActive && lastClosedReg?.status !== 'revoked' && !canAttend ? <p className="ui-m-0 text-sm text-text-muted">The attendee application window is closed.</p> : null}
      {user && !speaker && canSpeak ? <Button variant="outline" asChild><Link to={`/events/${event.id}/apply`}>Submit a speaker proposal</Link></Button> : null}
      {user && !speaker && !canSpeak && event.speaker_application_window.enabled ? <p className="ui-m-0 text-sm text-text-muted">The speaker application window is closed.</p> : null}
      {canExportIcs ? <Button variant="outline" loading={downloadingIcs} onClick={onDownloadIcs}><Calendar className="size-ext-16" aria-hidden="true" />Add to calendar (.ics)</Button> : null}
    </EventActionCard>
  </aside>;
}

import { Link } from 'react-router-dom';
import { Calendar, Mic, Ticket } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge } from '../ui/Card';
import { EventActionCard } from './EventActionCard';
import {
  EXTRA_SLOT_PENDING_NOTICE,
  registrationStatusBadgeTone,
  registrationStatusLabel,
  submissionStatusBadgeTone,
  submissionStatusLabel,
  WAITLIST_NOTICE,
} from '../../lib/format';
import type { EventView, RegistrationView, UserView, ViewerParticipationView } from '../../types/api';

interface EventParticipationSidebarProps {
  event: EventView;
  user: UserView | null;
  locationPathWithSearch: string;
  canExportIcs: boolean;
  downloadingIcs: boolean;
  isPublished: boolean;
  cancelWindowClosed: boolean;
  withdrawWindowClosed: boolean;
  speakerQuotaFull: boolean;
  canAttend: boolean;
  canJoinWaitlist: boolean;
  canSpeak: boolean;
  actionBusy: boolean;
  participation: ViewerParticipationView | null;
  hasConfirmedAttendee: boolean;
  confirmedEffectiveStatus: string;
  hasWaitlisted: boolean;
  waitlistEffectiveStatus: string;
  hasPendingAttendee: boolean;
  pendingEffectiveStatus: string;
  hasActiveSpeaker: boolean;
  lastClosedReg: RegistrationView | null;
  onDownloadIcs: () => void;
  onOpenApplyModal: (mode: 'apply' | 'waitlist') => void;
  onOpenCancelConfirm: () => void;
  onOpenParticipationCompare: () => void;
}

export function EventParticipationSidebar(props: EventParticipationSidebarProps) {
  const {
    event, user, locationPathWithSearch, canExportIcs, downloadingIcs, isPublished,
    cancelWindowClosed, withdrawWindowClosed, speakerQuotaFull, canAttend, canJoinWaitlist,
    canSpeak, actionBusy, participation, hasConfirmedAttendee, confirmedEffectiveStatus,
    hasWaitlisted, waitlistEffectiveStatus, hasPendingAttendee, pendingEffectiveStatus,
    hasActiveSpeaker, lastClosedReg, onDownloadIcs, onOpenApplyModal, onOpenCancelConfirm,
    onOpenParticipationCompare,
  } = props;

  const disabledAction = (label: string, reason: string) => (
    <div className="ui-flex ui-flex-col ui-gap-2">
      <Button disabled aria-disabled="true">{label}</Button>
      <p className="ui-m-0 text-sm text-text-muted">{reason}</p>
    </div>
  );

  const renderActions = () => {
    if (!user && (!isPublished || event.status === 'cancelled' || event.status === 'completed')) {
      return disabledAction(
        event.status === 'cancelled' ? 'Event canceled' : event.status === 'completed' ? 'Event completed' : 'Closed',
        event.status === 'cancelled' ? 'The organizers canceled this event.' : 'Registration is closed.',
      );
    }

    if (!user) {
      return isPublished ? (
        <div className="ui-flex ui-flex-col ui-gap-2">
          <Button asChild>
            <Link to="/login" state={{ from: locationPathWithSearch }}>
              Sign in to register
            </Link>
          </Button>
          <p className="ui-m-0 text-sm text-text-muted">Sign in before registering.</p>
        </div>
      ) : disabledAction('Closed', 'Registration is not open.');
    }

    if (hasConfirmedAttendee) {
      return (
        <div className="ui-flex ui-flex-col ui-gap-3">
          <Badge tone={registrationStatusBadgeTone(confirmedEffectiveStatus)}>
            <Ticket className="size-3" aria-hidden="true" />
            {registrationStatusLabel(confirmedEffectiveStatus, 'registered')}
          </Badge>
          <Button asChild><Link to="/me/participations">View QR ticket</Link></Button>
          {isPublished && !cancelWindowClosed ? (
            <Button variant="destructive-outline" onClick={onOpenCancelConfirm}>Cancel registration</Button>
          ) : <p className="ui-m-0 text-sm text-text-muted">The cancellation deadline has passed.</p>}
        </div>
      );
    }

    if (hasWaitlisted) {
      return (
        <div className="ui-flex ui-flex-col ui-gap-3">
          <Badge tone={registrationStatusBadgeTone(waitlistEffectiveStatus)}>
            {registrationStatusLabel(waitlistEffectiveStatus, 'waitlisted')}
          </Badge>
          <p className="ui-m-0 text-sm font-medium text-text-strong" role="status">
            Your waitlist position is {participation?.waitlist_position ?? '—'}
          </p>
          <p className="ui-m-0 text-sm text-text-muted">{WAITLIST_NOTICE}</p>
          {isPublished && !withdrawWindowClosed && waitlistEffectiveStatus === 'waitlisted' ? (
            <Button variant="outline" onClick={onOpenCancelConfirm}>Leave waitlist</Button>
          ) : null}
        </div>
      );
    }

    if (hasPendingAttendee) {
      const hasTargetedExtraSlot = Boolean(
        (
          participation as ViewerParticipationView & {
            has_targeted_extra_slot?: boolean;
          }
        )?.has_targeted_extra_slot,
      );
      return (
        <div className="ui-flex ui-flex-col ui-gap-3">
          <Badge tone={registrationStatusBadgeTone(pendingEffectiveStatus)}>
            {registrationStatusLabel(pendingEffectiveStatus, 'pending')}
          </Badge>
          {hasTargetedExtraSlot ? <Badge tone="outline">Extra slot pending review</Badge> : null}
          {disabledAction(
            'Pending review',
            pendingEffectiveStatus === 'event_cancelled'
              ? 'The event was canceled. This pending application can no longer be reviewed.'
              : hasTargetedExtraSlot
                ? EXTRA_SLOT_PENDING_NOTICE
                : 'Your registration application is pending admin review. Your spot is not reserved, and this is not an official ticket.',
          )}
          {isPublished && !withdrawWindowClosed ? (
            <Button variant="outline" onClick={onOpenCancelConfirm}>Withdraw application</Button>
          ) : null}
        </div>
      );
    }

    if (hasActiveSpeaker && participation) {
      const speakerLabel = participation.status === 'pending'
        ? 'Talk pending review'
        : participation.status === 'revision_requested'
          ? 'Edit submission'
          : participation.status === 'approved'
            ? 'View QR ticket'
            : participation.status === 'rejected'
              ? 'View feedback'
              : submissionStatusLabel(participation.status);
      return (
        <div className="ui-flex ui-flex-col ui-gap-3">
          <Badge tone={submissionStatusBadgeTone(participation.status)}><Mic className="size-3" aria-hidden="true" />Speaker: {submissionStatusLabel(participation.status)}</Badge>
          {participation.submission_id ? (
            <Button asChild><Link to={`/me/submissions/${participation.submission_id}`}>{speakerLabel}</Link></Button>
          ) : disabledAction(speakerLabel, 'The submission ID could not be found.')}
        </div>
      );
    }

    if (!isPublished || event.status === 'cancelled' || event.status === 'completed') {
      return disabledAction(
        event.status === 'cancelled' ? 'Event canceled' : event.status === 'completed' ? 'Event completed' : 'Closed',
        event.status === 'cancelled' ? 'The organizers canceled this event.' : 'Registration is closed.',
      );
    }

    return (
      <div className="ui-flex ui-flex-col ui-gap-3">
        {lastClosedReg ? (
          <Alert tone={lastClosedReg.status === 'rejected' ? 'destructive' : 'info'}>
            {lastClosedReg.status === 'rejected' ? 'Your previous application was rejected. You can submit a new application.' : 'You canceled your previous application.'}
          </Alert>
        ) : null}
        {canAttend ? (
          <Button size="lg" loading={actionBusy} onClick={() => onOpenApplyModal('apply')}>
            {lastClosedReg ? 'Apply again' : 'Register'}
          </Button>
        ) : canJoinWaitlist ? (
          <Button size="lg" loading={actionBusy} onClick={() => onOpenApplyModal('waitlist')}>
            Join waitlist
          </Button>
        ) : disabledAction('Closed', event.seats_remaining <= 0 ? 'The event is full.' : 'Registration is closed.')}
        {canSpeak ? (
          <Button asChild variant="outline"><Link to={`/events/${event.id}/apply`}>Submit a talk</Link></Button>
        ) : event.speaker_application_window.enabled ? (
          <div className="ui-flex ui-flex-col ui-gap-2">
            <Button variant="outline" disabled aria-disabled="true">{speakerQuotaFull ? 'Speaker capacity reached' : 'CFP closed'}</Button>
            <p className="ui-m-0 text-sm text-text-muted">The call for proposals is closed.</p>
          </div>
        ) : null}
        {canAttend && canSpeak ? (
          <Button variant="outline" size="sm" onClick={onOpenParticipationCompare}>Compare roles</Button>
        ) : null}
      </div>
    );
  };

  return (
    <aside className="md:sticky md:top-[calc(var(--layout-header-height)+var(--spacing-7))]">
      <EventActionCard event={event}>
        {renderActions()}
        {canExportIcs ? (
          <Button variant="outline" loading={downloadingIcs} onClick={onDownloadIcs}>
            <Calendar className="size-ext-16" aria-hidden="true" />Add to calendar (.ics)
          </Button>
        ) : null}
      </EventActionCard>
    </aside>
  );
}

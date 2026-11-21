import { Link } from 'react-router-dom';
import { Calendar, Mail, User as UserIcon } from 'lucide-react';
import { Alert } from '../../../components/ui/Alert';
import { ApplicantAttendanceBadge } from '../../../components/admin/ApplicantAttendanceBadge';
import { Button } from '../../../components/ui/Button';
import { Badge, Card } from '../../../components/ui/Card';
import {
  eventStatusLabel,
  formatEventDateTime,
  queueCategoryLabel,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from '../../../lib/format';
import type { RegistrationDetailController } from './useRegistrationDetailPage';
import type { RegistrationDetailDerived } from './derived';

export function RegistrationOverview({
  controller: c,
  derived: d,
}: {
  controller: RegistrationDetailController;
  derived: RegistrationDetailDerived;
}) {
  const { registration, actionSuccess, actionError, openPriorityModal, submitting } = c;
  const { effectiveStatus, resolvedCategory, confirmedSourceText, isPastOrInactiveEvent,
    isStalledLive, livePendingAge, canApproveWithPriorityOverride, canReviewPendingPublished } = d;
  if (!registration) return null;
  return (
    <>
    <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-end ui-gap-3">
      <Link to={`/admin/events/${registration.event.id}`} className="btn btn-outline btn-sm">
        View event details
      </Link>
    </div>

    {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}
    {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}

    <Card>
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div className="flex flex-col gap-2">
          <div className="pill-balance-row">
            <Badge tone={registrationStatusBadgeTone(effectiveStatus)}>
              {registrationStatusLabel(effectiveStatus, registration.status)}
            </Badge>
            <Badge tone="outline">Event: {eventStatusLabel(registration.event.status)}</Badge>
            <Badge tone={resolvedCategory === 'targeted_extra' ? 'ink' : 'neutral'}>
              {queueCategoryLabel(resolvedCategory)}
              {resolvedCategory === 'promoted_waitlist' &&
                registration.application?.original_waitlist_position
                ? ` (#${registration.application.original_waitlist_position})`
                : ''}
            </Badge>
            {confirmedSourceText && registration.status === 'registered' ? (
              <Badge tone="outline">Slot source: {confirmedSourceText}</Badge>
            ) : null}
            {!isPastOrInactiveEvent &&
              registration.status === 'pending' &&
              typeof registration.priority_rank === 'number' ? (
              <Badge tone="ink" className="tabular-nums">
                Priority #{registration.priority_rank}
              </Badge>
            ) : null}
            {isStalledLive ? <Badge tone="destructive">Review overdue</Badge> : null}
          </div>
          <h1 className="page-title page-title-sm">
            Attendance application: {registration.event.title}
          </h1>
          <div className="flex flex-wrap gap-4 text-xs text-muted tabular-nums">
            <span>Submitted: {formatEventDateTime(registration.applied_at)}</span>
            {livePendingAge ? <span>Time pending review: {livePendingAge}</span> : null}
            <span>
              Slot confirmed:{' '}
              {registration.registered_at
                ? formatEventDateTime(registration.registered_at)
                : '—'}
            </span>
            {registration.cancelled_at ? (
              <span>Canceled/withdrawn: {formatEventDateTime(registration.cancelled_at)}</span>
            ) : null}
          </div>
        </div>
      </div>
    </Card>

    {effectiveStatus === 'application_expired' ? (
      <Alert tone="warning" title="Event has started. The application has expired">
        The event start time has passed, so you can no longer approve or allocate extra slots for more
        attendees. You can still reject this application with a note to close the record.
      </Alert>
    ) : null}

    {registration.status === 'pending' && registration.event.status !== 'published' ? (
      <Alert tone="info" title="Event is no longer published">
        The event is currently {eventStatusLabel(registration.event.status).toLowerCase()}
        , so approving, allocating extra slots, and rejecting are unavailable.
      </Alert>
    ) : null}

    {canReviewPendingPublished && registration.review.approve_blocked_reason === 'own_application' ? (
      <Alert tone="warning" title="You cannot approve your own application">
        You submitted this application. Ask another admin to review it for approval or rejection.
      </Alert>
    ) : null}

    {canReviewPendingPublished &&
      registration.review.approve_blocked_reason === 'applicant_not_active' ? (
      <Alert tone="warning" title="Applicant account is suspended">
        Applications for inactive accounts cannot be approved, but you can still reject them
        with a note.
      </Alert>
    ) : null}

    {canReviewPendingPublished && registration.review.approve_blocked_reason === 'event_full' ? (
      <Alert tone="warning" title="Event is full">
        The event has reached maximum capacity ({registration.event.registered_count}/
        {registration.event.capacity}). You cannot approve on general capacity unless a slot opens up
        or you allocate a targeted extra slot for this applicant, but you can still reject the application with a
        note.
      </Alert>
    ) : null}

    {canApproveWithPriorityOverride ? (
      <Alert
        tone="warning"
        title="Eligible applicants who applied earlier are ahead of this one"
        action={
          <Button
            size="sm"
            variant="outline"
            disabled={submitting !== null}
            onClick={() => openPriorityModal()}
          >
            Approve with priority override
          </Button>
        }
      >
        This applicant is ranked{' '}
        <strong>#{registration.priority_rank ?? '—'}</strong>
        {(registration.ahead_count ?? 0) > 0
          ? ` (${registration.ahead_count} eligible applicants who applied earlier are still pending review on general capacity)`
          : ''}
        . Review the first application in line, or confirm a priority override with an audit reason.
      </Alert>
    ) : null}

    <div className="grid-2">
      <Card>
        <h2 className="card-subtitle">Applicant details</h2>
        <div className="flex flex-col gap-2 text-sm">
          <div className="flex items-center gap-2 flex-wrap">
            <UserIcon size={15} />
            <span className="font-medium">{registration.applicant.name}</span>
            <Badge tone={registration.applicant.status === 'active' ? 'ink' : 'destructive'}>
              {registration.applicant.status === 'active' ? 'Active' : 'Suspended'}
            </Badge>
          </div>
          <div className="flex items-center gap-2 text-muted">
            <Mail size={15} />
            <span>{registration.applicant.email}</span>
          </div>
          <div>
            <ApplicantAttendanceBadge
              applicantId={registration.applicant.id}
              attendance={registration.applicant_attendance}
            />
          </div>
        </div>
      </Card>

      <Card>
        <h2 className="card-subtitle">Event capacity</h2>
        <div className="flex flex-col gap-2 text-sm">
          <div className="flex items-center gap-2 text-muted">
            <Calendar size={15} />
            <span>Starts: {formatEventDateTime(registration.event.starts_at)}</span>
          </div>
          <div className="tabular-nums">
            <strong>Confirmed:</strong> {registration.event.registered_count} /{' '}
            {registration.event.capacity} · <strong>Seats left:</strong>{' '}
            {registration.event.seats_remaining}
          </div>
          {(registration.event.extra_registered_count ?? 0) > 0 ||
            (registration.event.active_allocated_extra_count ?? 0) > 0 ? (
            <div className="text-xs text-muted tabular-nums">
              Confirmed extra slots: {registration.event.extra_registered_count ?? 0} · Extra
              slots open for review: {registration.event.active_allocated_extra_count ?? 0}
            </div>
          ) : null}
          {registration.event.open_general_review_slots !== undefined ? (
            <div className="text-xs text-muted tabular-nums">
              Eligible general applications pending review: {registration.event.eligible_general_pending_count ?? 0}{' '}
              · Open review slots: {registration.event.open_general_review_slots}
            </div>
          ) : null}
        </div>
      </Card>
    </div>
    </>
  );
}

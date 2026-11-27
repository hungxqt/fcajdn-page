import { Link } from 'react-router-dom';
import { Mail, User as UserIcon } from 'lucide-react';
import { Alert } from '../../../components/ui/Alert';
import { ApplicantAttendanceBadge } from '../../../components/admin/ApplicantAttendanceBadge';
import { ApplicantProfileSummary } from '../../../components/admin/ApplicantProfileSummary';
import { Badge, Card } from '../../../components/ui/Card';
import { eventStatusLabel, formatEventDateTime, registrationStatusBadgeTone, registrationStatusLabel } from '../../../lib/format';
import type { RegistrationDetailController } from './useRegistrationDetailPage';
import type { RegistrationDetailDerived } from './derived';

export function RegistrationOverview({ controller: c, derived: d }: {
  controller: RegistrationDetailController;
  derived: RegistrationDetailDerived;
}) {
  const { registration } = c;
  if (!registration) return null;
  const aboveTarget = registration.event.registered_count !== null && registration.event.registered_count > registration.event.capacity;
  return (
    <>
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-end ui-gap-3">
        <Link to={`/admin/events/${registration.event.id}`} className="btn btn-outline btn-sm">View event details</Link>
      </div>
      {c.actionSuccess ? <Alert tone="success">{c.actionSuccess}</Alert> : null}
      {c.actionError ? <Alert tone="destructive">{c.actionError}</Alert> : null}
      <Card>
        <div className="flex flex-col gap-3">
          <div className="pill-balance-row">
            <Badge tone={registrationStatusBadgeTone(d.effectiveStatus)}>{registrationStatusLabel(d.effectiveStatus, registration.status)}</Badge>
            <Badge tone="outline">Event: {eventStatusLabel(registration.event.status)}</Badge>
            {registration.status === 'pending' ? <Badge tone="neutral">Awaiting manual review</Badge> : null}
            {registration.has_checked_in ? <Badge tone="ink">Checked in</Badge> : null}
            {registration.active_restriction?.status === 'active' ? <Badge tone="destructive">Self-service restricted</Badge> : null}
          </div>
          <h1 className="page-title page-title-sm wrap-anywhere">Attendance application: {registration.event.title}</h1>
          <div className="flex flex-wrap gap-4 text-xs text-muted tabular-nums">
            <span>Submitted: {formatEventDateTime(registration.applied_at)}</span>
            {d.livePendingAge ? <span>Time pending review: {d.livePendingAge}</span> : null}
            {registration.registered_at ? <span>Approved: {formatEventDateTime(registration.registered_at)}</span> : null}
            {registration.cancelled_at ? <span>Canceled: {formatEventDateTime(registration.cancelled_at)}</span> : null}
          </div>
        </div>
      </Card>
      {d.effectiveStatus === 'application_expired' ? (
        <Alert tone="warning" title="Event has started. The application has expired">This application can no longer be approved.</Alert>
      ) : null}
      {registration.status === 'pending' && registration.event.status !== 'published' ? (
        <Alert tone="info" title="Event is no longer published">This application cannot be approved while the event is {eventStatusLabel(registration.event.status).toLowerCase()}.</Alert>
      ) : null}
      {registration.review.approve_blocked_reason === 'own_application' ? (
        <Alert tone="warning" title="You cannot approve your own application">Ask another administrator to review this application.</Alert>
      ) : null}
      {registration.review.approve_blocked_reason === 'applicant_not_active' ? (
        <Alert tone="warning" title="Applicant account is suspended">Applications from inactive accounts cannot be approved.</Alert>
      ) : null}
      {registration.has_checked_in && d.isModeratableStatus ? (
        <Alert tone="info" title="Participant has already checked in">
          Because attendance check-in is already recorded, Reject and Revoke actions are locked.
        </Alert>
      ) : null}
      {aboveTarget ? (
        <Alert tone="warning" title="Attendance is above target capacity">
          {registration.event.registered_count} approved attendees exceed the target of {registration.event.capacity}. Capacity is advisory; review the venue limit before confirming additional applicants.
        </Alert>
      ) : null}
      <div className="grid-2">
        <Card>
          <h2 className="card-subtitle">Applicant details</h2>
          <div className="flex flex-col gap-2 text-sm">
            <div className="flex flex-wrap items-center gap-2">
              <div className="flex min-w-0 items-center gap-2">
                <UserIcon size={15} className="shrink-0" />
                <span className="min-w-0 wrap-anywhere font-medium">{registration.applicant.name}</span>
              </div>
              <Badge tone={registration.applicant.status === 'active' ? 'ink' : 'destructive'}>{registration.applicant.status === 'active' ? 'Active' : 'Suspended'}</Badge>
            </div>
            <div className="flex items-center gap-2 text-muted">
              <Mail size={15} className="shrink-0" />
              <span className="min-w-0 wrap-anywhere">{registration.applicant.email}</span>
            </div>
            <ApplicantProfileSummary applicant={registration.applicant} />
            <ApplicantAttendanceBadge applicantId={registration.applicant.id} attendance={registration.applicant_attendance} />
          </div>
        </Card>
        <Card>
          <h2 className="card-subtitle">Capacity overview</h2>
          <div className="flex flex-col gap-2 text-sm">
            <div>Confirmed attendees: <strong>{registration.event.registered_count} / {registration.event.capacity} target</strong></div>
            <div>Event starts: {formatEventDateTime(registration.event.starts_at)}</div>
          </div>
        </Card>
      </div>
    </>
  );
}

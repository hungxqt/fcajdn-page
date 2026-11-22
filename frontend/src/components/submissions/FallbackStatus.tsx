import { Link } from 'react-router-dom';
import { Alert } from '../ui/Alert';
import type { AttendeeFallbackView } from '../../types/api';
import { formatEventDateTime } from '../../lib/format';

const WAITLIST_NOTICE =
  'A place is not guaranteed while you are waitlisted. When space becomes available, your application moves to pending review. Your place is confirmed only after admin approval.';
const PROMOTION_NOTICE =
  'Promotion from the waitlist to pending review does not mean approval and does not hold a place. Your place is confirmed only after admin approval.';

function fallbackStatusLabel(effectiveStatus: string | null, participationStatus?: string | null): string {
  switch (effectiveStatus) {
    case 'requested': return 'Fallback requested';
    case 'activated':
      switch (participationStatus) {
        case 'waitlisted': return 'Waitlisted';
        case 'pending': return 'Fallback pending review';
        case 'registered': return 'Approved';
        case 'rejected': return 'Rejected';
        case 'cancelled': return 'Canceled';
        default: return 'Fallback registration created';
      }
    case 'unavailable': return 'Registration unavailable';
    case 'cancelled': return 'Fallback canceled';
    case 'superseded_approved': return 'Fallback not needed (talk approved)';
    default: return 'No fallback requested';
  }
}

function fallbackOutcomeLabel(outcome: string | null): string | null {
  switch (outcome) {
    case 'event_started': return 'The event started before the speaker proposal was reviewed.';
    case 'event_cancelled': return 'Event canceled.';
    case 'event_completed': return 'Event completed.';
    case 'applicant_not_active': return 'Your account was suspended when the fallback was processed.';
    case 'application_limit_reached': return 'You reached the registration application limit for this event.';
    case 'active_conflict': return 'You already have another participation type for this event.';
    case 'user_unchecked': return 'You cleared the attendee fallback option.';
    case 'speaker_withdrawn': return 'The fallback was not activated because you withdrew your speaker proposal.';
    case 'created_waitlisted': return 'The event was full, so you were added to the waitlist.';
    case 'created_pending': return 'A fallback registration was created and is pending admin review.';
    default: return null;
  }
}

/**
 * v1.7 attendee fallback outcome of a speaker submission (D6, D16). `audience = 'owner'` links to
 * the resulting registration in "My registrations"; `'admin'` links to the admin review page.
 */
export function FallbackStatus({
  fallback,
  audience,
}: {
  fallback: AttendeeFallbackView | undefined;
  audience: 'owner' | 'admin';
}) {
  if (!fallback || (!fallback.requested && fallback.intent_status === null)) {
    return null;
  }
  const effective = fallback.effective_status ?? fallback.intent_status;
  const label = fallbackStatusLabel(effective, fallback.activated_participation_status);
  const outcome = fallbackOutcomeLabel(fallback.outcome_reason);
  const tone =
    effective === 'unavailable'
      ? 'destructive'
      : effective === 'activated' && fallback.activated_participation_status === 'registered'
        ? 'success'
        : 'info';
  const registrationLink = fallback.activated_registration_id
    ? audience === 'owner'
      ? '/me/participations'
      : `/admin/registrations/${fallback.activated_registration_id}`
    : null;

  return (
    <section aria-labelledby="fallback-status-title" className="mt-4">
      <Alert tone={tone} title="Attendee fallback">
        <span id="fallback-status-title">
          <strong>{label}</strong>
        </span>
        {outcome ? <div className="mt-1">{outcome}</div> : null}
        {effective === 'requested' ? (
          <div className="text-xs mt-1">
            This is only a fallback request. It is not a registration application and does not hold a place.
          </div>
        ) : null}
        {fallback.activated_participation_status === 'waitlisted' ? (
          <div className="text-xs mt-1">{WAITLIST_NOTICE}</div>
        ) : null}
        {fallback.activated_participation_status === 'pending' ? (
          <div className="text-xs mt-1">{PROMOTION_NOTICE}</div>
        ) : null}
        {fallback.reason ? (
          <div className="text-xs mt-2 pre-line">
            Reason for attending: {fallback.reason}
          </div>
        ) : null}
        {fallback.resolved_at ? (
          <div className="text-xs text-subtle mt-1">
            Updated {formatEventDateTime(fallback.resolved_at)}
          </div>
        ) : null}
        {registrationLink ? (
          <div className="mt-2">
            <Link to={registrationLink} className="btn btn-secondary btn-sm">
              {audience === 'owner' ? 'View registration application' : 'Open registration application'}
            </Link>
          </div>
        ) : null}
      </Alert>
    </section>
  );
}

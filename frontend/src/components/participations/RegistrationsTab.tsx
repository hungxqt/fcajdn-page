import { Link } from 'react-router-dom';
import { Calendar, MessageSquare, Ticket } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import { NativeSelect } from '../ui/NativeSelect';
import {
  computeEffectiveRegistrationStatus,
  formatDateRange,
  formatEventDateTime,
  registrationStatusBadgeTone,
} from '../../lib/format';
import type { ListResponse, RegistrationView } from '../../types/api';

export type RegistrationFilterStatus =
  | 'all'
  | 'waitlisted'
  | 'pending'
  | 'registered'
  | 'rejected'
  | 'cancelled';

export type RegistrationTimeFilter = 'upcoming' | 'past' | 'all';

export type RegistrationSortOption =
  | '-applied_at'
  | 'applied_at'
  | 'event_starts_at'
  | '-event_starts_at';

const WAITLIST_NOTICE =
  'A place is not guaranteed while you are waitlisted. When space becomes available, your application moves to pending review. Your place is confirmed only after admin approval.';
const PROMOTION_NOTICE =
  'Promotion from the waitlist to pending review does not mean approval and does not hold a place. Your place is confirmed only after admin approval.';
const EXTRA_SLOT_PENDING_NOTICE =
  'Your application received an extra slot for organizer review. Attendance is not confirmed, and no ticket has been issued. Your place is confirmed only after admin approval.';

function registrationStatusLabel(effectiveStatus: string, rawStatus?: RegistrationView['status']): string {
  switch (effectiveStatus) {
    case 'waitlisted': return 'Waitlisted';
    case 'waitlist_expired': return 'Waitlist expired';
    case 'pending': return 'Pending review';
    case 'registered': return 'Approved';
    case 'rejected': return 'Rejected';
    case 'cancelled': return 'Canceled';
    case 'application_expired': return 'Application expired';
    case 'event_cancelled': return 'Event canceled';
    case 'event_completed': return 'Completed';
    default: return rawStatus === 'cancelled' ? 'Canceled' : effectiveStatus;
  }
}

export function RegistrationsTab({
  regs,
  regsLoading,
  regsError,
  regSuccess,
  regStatus,
  regTime,
  regSort,
  hasRegFilter,
  nowMs,
  downloadingIcsRowIds,
  onStatusChange,
  onTimeChange,
  onSortChange,
  onResetFilters,
  onPageChange,
  onRequestCancel,
  onDownloadRowIcs,
}: {
  regs: ListResponse<RegistrationView> | null;
  regsLoading: boolean;
  regsError: string | null;
  regSuccess: string | null;
  regStatus: RegistrationFilterStatus;
  regTime: RegistrationTimeFilter;
  regSort: RegistrationSortOption;
  hasRegFilter: boolean;
  nowMs: number;
  downloadingIcsRowIds: Set<string>;
  onStatusChange: (status: RegistrationFilterStatus) => void;
  onTimeChange: (time: RegistrationTimeFilter) => void;
  onSortChange: (sort: RegistrationSortOption) => void;
  onResetFilters: () => void;
  onPageChange: (page: number) => void;
  onRequestCancel: (reg: RegistrationView) => void;
  onDownloadRowIcs: (rowId: string, eventId: string) => void;
}) {
  return (
    <div className="flex flex-col gap-4">
      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <NativeSelect
            aria-label="Filter registration status"
            className="w-auto"
            value={regStatus}
            onChange={(e) => onStatusChange(e.target.value as RegistrationFilterStatus)}
          >
            <option value="all">All statuses</option>
            <option value="waitlisted">Waitlisted</option>
            <option value="pending">Pending review</option>
            <option value="registered">Approved</option>
            <option value="rejected">Rejected</option>
            <option value="cancelled">Canceled</option>
          </NativeSelect>

          <NativeSelect
            aria-label="Filter event time"
            className="w-auto"
            value={regTime}
            onChange={(e) => onTimeChange(e.target.value as RegistrationTimeFilter)}
          >
            <option value="all">All time</option>
            <option value="upcoming">Upcoming</option>
            <option value="past">Past</option>
          </NativeSelect>

          <NativeSelect
            aria-label="Sort registrations"
            className="w-auto"
            value={regSort}
            onChange={(e) => onSortChange(e.target.value as RegistrationSortOption)}
          >
            <option value="-applied_at">Newest applications first</option>
            <option value="applied_at">Oldest applications first</option>
            <option value="event_starts_at">Nearest event first</option>
            <option value="-event_starts_at">Farthest event first</option>
          </NativeSelect>
        </div>
      </Card>

      {regsError ? <Alert tone="destructive">{regsError}</Alert> : null}
      {regSuccess ? <Alert tone="success">{regSuccess}</Alert> : null}

      {regsLoading && !regs ? (
        <LoadingState label="Loading registrations..." />
      ) : !regs || regs.data.length === 0 ? (
        hasRegFilter ? (
          <EmptyState
            title="No registrations match these filters"
            description="Try changing the status or event time filter."
            action={
              <Button variant="outline" onClick={onResetFilters}>
                Clear filters
              </Button>
            }
          />
        ) : (
          <EmptyState
            title="No registrations yet"
            description="Find an event you are interested in and register."
            action={
              <Link to="/events" className="btn btn-primary">
                Browse events
              </Link>
            }
          />
        )
      ) : (
        <>
          <div className="flex flex-col gap-3">
            {regs.data.map((reg) => {
              const effective = computeEffectiveRegistrationStatus(
                reg.status,
                reg.event.status,
                reg.event.starts_at,
                reg.effective_status,
                nowMs,
              );
              const canWithdrawPending =
                reg.status === 'pending' &&
                effective === 'pending' &&
                reg.event.status === 'published' &&
                (!reg.can_cancel_until ||
                  new Date(reg.can_cancel_until).getTime() > nowMs);
              const canLeaveWaitlist =
                reg.status === 'waitlisted' &&
                effective === 'waitlisted' &&
                reg.event.status === 'published' &&
                (!reg.can_cancel_until ||
                  new Date(reg.can_cancel_until).getTime() > nowMs);
              const fromFallback = reg.application?.source_type === 'speaker_fallback';
              const promoted = Boolean(reg.application?.promoted_at);
              const hasTargetedExtraPending = Boolean(
                reg.has_targeted_extra_slot ||
                  reg.application?.promotion_mode === 'targeted_extra',
              );
              const canCancelConfirmed =
                reg.status === 'registered' &&
                effective === 'registered' &&
                reg.event.status === 'published' &&
                (!reg.can_cancel_until ||
                  new Date(reg.can_cancel_until).getTime() > nowMs);
              const eventStartsMs = new Date(reg.event.starts_at).getTime();
              const canReapply =
                (reg.status === 'rejected' || reg.status === 'cancelled') &&
                reg.event.status === 'published' &&
                (!Number.isFinite(eventStartsMs) || eventStartsMs > nowMs);
              const canViewTicket =
                reg.status === 'registered' ||
                (reg.status === 'cancelled' && Boolean(reg.registered_at));
              const canExportRowIcs =
                reg.status === 'registered' &&
                (reg.event.status === 'published' ||
                  reg.event.status === 'completed' ||
                  reg.event.status === 'cancelled');
              const eventEndsMs = new Date(reg.event.ends_at).getTime();
              const canGiveFeedback =
                reg.status === 'registered' &&
                (reg.event.status === 'published' || reg.event.status === 'completed') &&
                Number.isFinite(eventEndsMs) &&
                nowMs >= eventEndsMs &&
                nowMs < eventEndsMs + 30 * 24 * 60 * 60 * 1000;
              const appliedAt = reg.applied_at ?? reg.registered_at;

              return (
                <Card key={reg.id} compact>
                  <div className="flex items-start justify-between gap-4 flex-wrap">
                    <div className="participation-item-main">
                      <div className="flex items-center gap-2 flex-wrap">
                        <Badge tone={registrationStatusBadgeTone(effective)}>
                          {registrationStatusLabel(effective, reg.status)}
                          {effective === 'waitlisted' && reg.waitlist_position
                            ? ` · position #${reg.waitlist_position}`
                            : ''}
                        </Badge>
                        {reg.status === 'registered' && effective !== 'registered' ? (
                          <Badge tone="ink">Registration confirmed</Badge>
                        ) : null}
                        {effective === 'pending' && hasTargetedExtraPending ? (
                          <Badge tone="outline">Extra slot pending review</Badge>
                        ) : null}
                        {fromFallback ? (
                          <Badge tone="outline">Fallback from speaker proposal</Badge>
                        ) : null}
                        {appliedAt ? (
                          <span className="text-xs text-subtle tabular-nums">
                            Applied {formatEventDateTime(appliedAt)}
                          </span>
                        ) : null}
                        {reg.registered_at && reg.application ? (
                          <span className="text-xs text-subtle tabular-nums">
                            · Confirmed {formatEventDateTime(reg.registered_at)}
                          </span>
                        ) : null}
                      </div>
                      <Link
                        to={`/events/${reg.event.id}`}
                        className="participation-item-title"
                      >
                        {reg.event.title}
                      </Link>
                      <div className="text-sm text-muted mt-1 tabular-nums">
                        {formatDateRange(reg.event.starts_at, reg.event.ends_at)}
                      </div>

                      {effective === 'waitlisted' ? (
                        <div className="mt-2 text-xs text-subtle" role="note">
                          {WAITLIST_NOTICE}
                        </div>
                      ) : effective === 'waitlist_expired' ? (
                        <div className="mt-2 text-xs text-subtle">
                          The event started while you were still on the waitlist.
                        </div>
                      ) : reg.status === 'waitlisted' && effective === 'event_completed' ? (
                        <div className="mt-2 text-xs text-subtle">
                          The event ended while you were still on the waitlist.
                        </div>
                      ) : reg.status === 'waitlisted' && effective === 'event_cancelled' ? (
                        <div className="mt-2 text-xs text-subtle">
                          The event was canceled. The waitlist is no longer active.
                        </div>
                      ) : effective === 'pending' && hasTargetedExtraPending ? (
                        <div className="mt-2 text-xs text-subtle" role="note">
                          {EXTRA_SLOT_PENDING_NOTICE}
                        </div>
                      ) : effective === 'pending' && promoted ? (
                        <div className="mt-2 text-xs text-subtle" role="note">
                          You were promoted from the waitlist to pending review. {PROMOTION_NOTICE}
                        </div>
                      ) : effective === 'pending' ? (
                        <div className="mt-2 text-xs text-subtle">
                          Your application is pending organizer review. A place has not been held,
                          and this is not an official ticket.
                        </div>
                      ) : effective === 'application_expired' ? (
                        <div className="mt-2 text-xs text-subtle">
                          The event started while your application was pending review. It can no
                          longer be approved or withdrawn.
                        </div>
                      ) : reg.status === 'pending' && effective === 'event_completed' ? (
                        <div className="mt-2 text-xs text-subtle">
                          The event ended while your application was pending review.
                        </div>
                      ) : reg.status === 'pending' && effective === 'event_cancelled' ? (
                        <div className="mt-2 text-xs text-subtle">
                          The event was canceled. The pending application will not be reviewed.
                        </div>
                      ) : null}

                      {reg.application?.reason ? (
                        <div className="mt-2 text-xs note-box">
                          <strong>Reason for attending:</strong> {reg.application.reason}
                        </div>
                      ) : null}

                      {reg.application?.review_note ? (
                        <div
                          className={`mt-2 text-xs ${
                            reg.status === 'rejected' ? 'note-box-destructive' : 'note-box'
                          }`}
                        >
                          <strong>Review feedback:</strong> {reg.application.review_note}
                        </div>
                      ) : null}
                    </div>

                    <div className="flex items-center gap-2 flex-wrap">
                      {canViewTicket ? (
                        <Link
                          to={`/me/participations/${encodeURIComponent(reg.id)}/ticket`}
                          className={
                            effective === 'registered'
                              ? 'btn btn-primary btn-sm'
                              : 'btn btn-outline btn-sm'
                          }
                        >
                          <Ticket size={14} aria-hidden="true" />
                          View ticket
                        </Link>
                      ) : null}
                      {canExportRowIcs ? (
                        <Button
                          variant="outline"
                          size="sm"
                          loading={downloadingIcsRowIds.has(reg.id)}
                          onClick={() => onDownloadRowIcs(reg.id, reg.event.id)}
                        >
                          <Calendar size={14} aria-hidden="true" />
                          Add to calendar (.ics)
                        </Button>
                      ) : null}
                      {canGiveFeedback ? (
                        <Link
                          to={`/events/${encodeURIComponent(reg.event.id)}?tab=feedback`}
                          className="btn btn-outline btn-sm"
                        >
                          <MessageSquare size={14} aria-hidden="true" />
                          Rate event
                        </Link>
                      ) : null}
                      <Link to={`/events/${reg.event.id}`} className="btn btn-secondary btn-sm">
                        View event
                      </Link>
                      {canWithdrawPending ? (
                        <Button
                          variant="destructive-outline"
                          size="sm"
                          onClick={() => onRequestCancel(reg)}
                        >
                          Withdraw
                        </Button>
                      ) : null}
                      {canLeaveWaitlist ? (
                        <Button
                          variant="destructive-outline"
                          size="sm"
                          onClick={() => onRequestCancel(reg)}
                        >
                          Leave waitlist
                        </Button>
                      ) : null}
                      {canCancelConfirmed ? (
                        <Button
                          variant="destructive-outline"
                          size="sm"
                          onClick={() => onRequestCancel(reg)}
                        >
                          Cancel registration
                        </Button>
                      ) : null}
                      {canReapply ? (
                        <Link to={`/events/${reg.event.id}`} className="btn btn-outline btn-sm">
                          Apply again
                        </Link>
                      ) : null}
                    </div>
                  </div>
                </Card>
              );
            })}
          </div>
          <Pagination meta={regs.meta} onPageChange={onPageChange} />
        </>
      )}
    </div>
  );
}

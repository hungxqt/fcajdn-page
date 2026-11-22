import { Link } from 'react-router-dom';
import { ArrowRight, Calendar, MessageSquare, Ticket } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import { NativeSelect } from '../ui/NativeSelect';
import { computeEffectiveRegistrationStatus } from '../../lib/format';
import { inMonth, monthOptions, sortByEventStart, sortUpcomingThenPast } from '../../lib/monthFilter';
import { registrationTone } from '../../lib/statusTone';
import { StatusPill } from '../ui/StatusPill';
import { formatEventCardDate, formatEventTime } from '../../lib/eventFormat';
import type { ListResponse, MyRegistrationApplicationView, RegistrationView } from '../../types/api';

export type RegistrationFilterStatus =
  | 'all'
  | 'waitlisted'
  | 'pending'
  | 'registered'
  | 'rejected'
  | 'cancelled';

/** '' = all events, otherwise a YYYY-MM month. */
export type RegistrationTimeFilter = string;

export type RegistrationSortOption =
  | '-applied_at'
  | 'applied_at'
  | 'event_starts_at'
  | '-event_starts_at'
  | 'upcoming_first';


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
  const months = monthOptions(regTime, regs?.data.map((reg) => reg.event.starts_at) ?? []);
  const filtered = regs ? regs.data.filter((reg) => inMonth(reg.event.starts_at, regTime)) : [];
  const rows =
    regSort === 'upcoming_first'
      ? sortUpcomingThenPast(filtered)
      : sortByEventStart(filtered, regSort === 'event_starts_at' ? 'asc' : 'desc');
  return (
    <div className="flex flex-col gap-4">
      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <NativeSelect
            aria-label="Filter registration status"
            className="filter-select min-h-ext-48 w-auto"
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
            aria-label="Filter by month"
            className="filter-select min-h-ext-48 w-auto"
            value={regTime}
            onChange={(e) => onTimeChange(e.target.value)}
          >
            <option value="">All events</option>
            {months.map((option) => <option key={option.value} value={option.value}>{option.label}</option>)}
          </NativeSelect>

          <NativeSelect
            aria-label="Sort registrations"
            className="filter-select min-h-ext-48 w-auto"
            value={regSort}
            onChange={(e) => onSortChange(e.target.value as RegistrationSortOption)}
          >
            <option value="upcoming_first">Upcoming first</option>
            <option value="-event_starts_at">Newest event first</option>
            <option value="event_starts_at">Oldest event first</option>
          </NativeSelect>
        </div>
      </Card>

      {regsError ? <Alert tone="destructive">{regsError}</Alert> : null}
      {regSuccess ? <Alert tone="success">{regSuccess}</Alert> : null}

      {regsLoading && !regs ? (
        <LoadingState label="Loading registrations..." />
      ) : !regs || rows.length === 0 ? (
        hasRegFilter ? (
          <EmptyState
            title="No registrations match these filters"
            description="Try a different status or month."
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
            {rows.map((reg) => {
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
                (reg as RegistrationView & { has_targeted_extra_slot?: boolean })
                  .has_targeted_extra_slot ||
                  (
                    reg.application as
                      | (MyRegistrationApplicationView & { promotion_mode?: string | null })
                      | null
                  )?.promotion_mode === 'targeted_extra',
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

              const past = effective === 'event_completed' || effective === 'event_cancelled' || (Number.isFinite(eventEndsMs) && nowMs >= eventEndsMs);
              const date = formatEventCardDate(reg.event.starts_at);
              const note =
                effective === 'waitlisted'
                  ? reg.waitlist_position
                    ? `You are #${reg.waitlist_position} on the waitlist. You move to review when a spot opens`
                    : 'You move to review when a spot opens'
                  : effective === 'pending' && hasTargetedExtraPending
                    ? 'Extra slot granted, waiting for organizer review'
                    : effective === 'pending' && promoted
                      ? 'Promoted from the waitlist, waiting for organizer review'
                      : effective === 'pending'
                        ? 'Waiting for organizer review'
                        : effective === 'waitlist_expired'
                          ? 'The event started while you were on the waitlist'
                          : effective === 'application_expired'
                            ? 'The event started before your application was reviewed'
                            : reg.status === 'rejected' && reg.application?.review_note
                              ? reg.application.review_note
                              : null;

              return (
                <Card key={reg.id} compact data-slot="registration-card" data-phase={past ? 'past' : 'upcoming'}>
                  <div className="grid grid-cols-1 ui-gap-4 md:grid-cols-12 md:items-center">
                    <div className="event-date-heading registration-date md:col-span-2" data-phase={past ? 'past' : 'upcoming'}>
                      <span className="event-date-weekday block font-mono text-xs font-semibold uppercase tracking-heading">{date.weekday}</span>
                      <span className="block text-2xl font-semibold leading-heading tracking-heading tabular-nums">{date.monthDay}</span>
                      <span className="block font-mono text-xs tabular-nums">{date.year}</span>
                    </div>

                    <div className="ui-flex ui-flex-col ui-gap-2 min-w-0 md:col-span-6">
                      <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                        <StatusPill tone={registrationTone(effective)}>
                          {registrationStatusLabel(effective, reg.status)}
                        </StatusPill>
                        {fromFallback ? <Badge tone="outline">From speaker proposal</Badge> : null}
                      </div>
                      <Link
                        to={`/events/${reg.event.id}`}
                        className={`registration-title text-xl font-semibold leading-heading tracking-heading ${past ? 'text-text-muted' : 'text-text-strong'}`}
                      >
                        {reg.event.title}
                      </Link>
                      <span className={`event-time-range registration-time ui-flex ui-items-center ui-gap-2 self-start font-mono text-sm font-semibold tabular-nums ${past ? 'event-time-well-past' : ''}`} data-slot="registration-time">
                        <span><span className="sr-only">Starts </span>{formatEventTime(reg.event.starts_at)}</span>
                        <ArrowRight className="size-ext-16 shrink-0 text-text-muted" aria-hidden="true" />
                        <span><span className="sr-only">Ends </span>{formatEventTime(reg.event.ends_at)}</span>
                        <span className="text-xs font-normal text-text-muted">GMT+7</span>
                      </span>
                      {note ? (
                        <p className={`ui-m-0 text-sm ${reg.status === 'rejected' ? 'text-status-error-text' : 'text-text-muted'}`} role="note">{note}</p>
                      ) : null}
                    </div>

                    <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 md:col-span-4 md:justify-end">
                      {canViewTicket ? (
                        <Link
                          to={`/me/participations/${encodeURIComponent(reg.id)}/ticket`}
                          className={effective === 'registered' ? 'btn btn-primary btn-sm' : 'btn btn-outline btn-sm'}
                        >
                          <Ticket size={14} aria-hidden="true" />
                          View ticket
                        </Link>
                      ) : null}
                      {canExportRowIcs && !past ? (
                        <Button
                          variant="outline"
                          size="sm"
                          loading={downloadingIcsRowIds.has(reg.id)}
                          onClick={() => onDownloadRowIcs(reg.id, reg.event.id)}
                        >
                          <Calendar size={14} aria-hidden="true" />
                          Add to calendar
                        </Button>
                      ) : null}
                      {canGiveFeedback ? (
                        <Link to={`/events/${encodeURIComponent(reg.event.id)}?tab=feedback`} className="btn btn-outline btn-sm">
                          <MessageSquare size={14} aria-hidden="true" />
                          Rate event
                        </Link>
                      ) : null}
                      {canReapply ? (
                        <Link to={`/events/${reg.event.id}`} className="btn btn-outline btn-sm">
                          Apply again
                        </Link>
                      ) : null}
                      {canWithdrawPending ? (
                        <Button variant="destructive-outline" size="sm" onClick={() => onRequestCancel(reg)}>Withdraw</Button>
                      ) : null}
                      {canLeaveWaitlist ? (
                        <Button variant="destructive-outline" size="sm" onClick={() => onRequestCancel(reg)}>Leave waitlist</Button>
                      ) : null}
                      {canCancelConfirmed ? (
                        <Button variant="destructive-outline" size="sm" onClick={() => onRequestCancel(reg)}>Cancel</Button>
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

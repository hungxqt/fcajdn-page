import { Link } from 'react-router-dom';
import { Calendar, FileText, Ticket } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import { NativeSelect } from '../ui/NativeSelect';
import {
  computeEffectiveSubmissionStatus,
  formatEventDateTime,
} from '../../lib/format';
import { inMonth, monthOptions, sortByEventStart, sortUpcomingThenPast } from '../../lib/monthFilter';
import { submissionTone } from '../../lib/statusTone';
import { StatusPill } from '../ui/StatusPill';
import type { ListResponse, SpeakerSubmissionView } from '../../types/api';

/** '' = all events, otherwise a YYYY-MM month. */
export type SubmissionTimeFilter = string;

export type SubmissionSortOption =
  | '-submitted_at'
  | 'submitted_at'
  | 'event_starts_at'
  | '-event_starts_at'
  | 'upcoming_first';

function speakerApplicationStatusLabel(status: string): string {
  switch (status) {
    case 'pending': return 'Pending review';
    case 'revision_requested': return 'Changes requested';
    case 'approved': return 'Approved';
    case 'rejected': return 'Rejected';
    case 'withdrawn': return 'Withdrawn';
    case 'revoked': return 'Revoked';
    case 'event_cancelled': return 'Event canceled';
    case 'event_completed': return 'Completed';
    default: return status;
  }
}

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

export function SubmissionsTab({
  subs,
  subsLoading,
  subsError,
  subStatus,
  subTime,
  subSort,
  hasSubFilter,
  downloadingIcsRowIds,
  onStatusChange,
  onTimeChange,
  onSortChange,
  onResetFilters,
  onPageChange,
  onDownloadRowIcs,
}: {
  subs: ListResponse<SpeakerSubmissionView> | null;
  subsLoading: boolean;
  subsError: string | null;
  subStatus: string;
  subTime: SubmissionTimeFilter;
  subSort: SubmissionSortOption;
  hasSubFilter: boolean;
  downloadingIcsRowIds: Set<string>;
  onStatusChange: (status: string) => void;
  onTimeChange: (time: SubmissionTimeFilter) => void;
  onSortChange: (sort: SubmissionSortOption) => void;
  onResetFilters: () => void;
  onPageChange: (page: number) => void;
  onDownloadRowIcs: (rowId: string, eventId: string) => void;
}) {
  const months = monthOptions(subTime, subs?.data.map((sub) => sub.event.starts_at) ?? []);
  const filtered = subs ? subs.data.filter((sub) => inMonth(sub.event.starts_at, subTime)) : [];
  const rows =
    subSort === 'upcoming_first'
      ? sortUpcomingThenPast(filtered)
      : sortByEventStart(filtered, subSort === 'event_starts_at' ? 'asc' : 'desc');
  return (
    <div className="flex flex-col gap-4">
      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <NativeSelect
            aria-label="Filter proposal status"
            className="filter-select min-h-ext-48 w-auto"
            value={subStatus}
            onChange={(e) => onStatusChange(e.target.value)}
          >
            <option value="all">All statuses</option>
            <option value="pending">Pending review</option>
            <option value="revision_requested">Changes requested</option>
            <option value="approved">Approved</option>
            <option value="rejected">Rejected</option>
            <option value="withdrawn">Withdrawn</option>
            <option value="revoked">Revoked</option>
          </NativeSelect>

          <NativeSelect
            aria-label="Filter by month"
            className="filter-select min-h-ext-48 w-auto"
            value={subTime}
            onChange={(e) => onTimeChange(e.target.value)}
          >
            <option value="">All events</option>
            {months.map((option) => <option key={option.value} value={option.value}>{option.label}</option>)}
          </NativeSelect>

          <NativeSelect
            aria-label="Sort proposals"
            className="filter-select min-h-ext-48 w-auto"
            value={subSort}
            onChange={(e) => onSortChange(e.target.value as SubmissionSortOption)}
          >
            <option value="upcoming_first">Upcoming first</option>
            <option value="-event_starts_at">Newest event first</option>
            <option value="event_starts_at">Oldest event first</option>
          </NativeSelect>
        </div>
      </Card>

      {subsError ? <Alert tone="destructive">{subsError}</Alert> : null}

      {subsLoading && !subs ? (
        <LoadingState label="Loading speaker proposals..." />
      ) : !subs || rows.length === 0 ? (
        hasSubFilter ? (
          <EmptyState
            title="No speaker proposals match these filters"
            description="Try a different status or month."
            action={
              <Button variant="outline" onClick={onResetFilters}>
                Clear filters
              </Button>
            }
          />
        ) : (
          <EmptyState
            title="No proposals yet"
            description="Choose an event with an open call for proposals to submit your talk."
            action={
              <Link to="/events" className="btn btn-primary">
                Find an open call for proposals
              </Link>
            }
          />
        )
      ) : (
        <>
          <div className="flex flex-col gap-3">
            {rows.map((sub) => {
              const effective = computeEffectiveSubmissionStatus(
                sub.status,
                sub.event.status,
                sub.effective_status,
              );
              const canViewSpeakerTicket =
                Boolean(sub.participation_id) &&
                (sub.status === 'approved' ||
                  sub.status === 'revoked' ||
                  (sub.status === 'withdrawn' && Boolean(sub.reviewed_at)));
              const canExportSpeakerIcs =
                sub.status === 'approved' &&
                (sub.event.status === 'published' ||
                  sub.event.status === 'completed' ||
                  sub.event.status === 'cancelled');

              return (
                <Card key={sub.id} compact>
                  <div className="flex items-start justify-between gap-4 flex-wrap">
                    <div className="participation-item-main">
                      <div className="flex items-center gap-2 flex-wrap">
                        <StatusPill tone={submissionTone(effective)}>
                          {speakerApplicationStatusLabel(effective)}
                        </StatusPill>
                        {sub.attendee_fallback?.intent_status ? (
                          <Badge tone="outline">
                            {fallbackStatusLabel(
                              sub.attendee_fallback.effective_status ??
                                sub.attendee_fallback.intent_status,
                              sub.attendee_fallback.activated_participation_status,
                            )}
                          </Badge>
                        ) : null}
                        {sub.file ? (
                          <Badge tone="outline">
                            <FileText size={12} aria-hidden="true" />
                            {sub.file.original_filename}
                          </Badge>
                        ) : null}
                        <span className="text-xs text-subtle tabular-nums">
                          Submitted {formatEventDateTime(sub.submitted_at)}
                        </span>
                      </div>

                      <Link
                        to={`/me/submissions/${sub.id}`}
                        className="participation-item-title"
                      >
                        {sub.topic_title}
                      </Link>

                      <div className="text-sm text-muted mt-1">
                        Event: <strong>{sub.event.title}</strong> ·{' '}
                        <span className="tabular-nums">
                          {formatEventDateTime(sub.event.starts_at)}
                        </span>
                      </div>

                      {(sub.status === 'pending' || sub.status === 'revision_requested') &&
                      effective === 'event_completed' ? (
                        <div className="mt-2 text-xs text-subtle">
                          The event ended while the proposal was pending. You can no longer edit,
                          withdraw, or upload new slides. Existing slides can still be downloaded
                          while they are retained.
                        </div>
                      ) : (sub.status === 'pending' || sub.status === 'revision_requested') &&
                        effective === 'event_cancelled' ? (
                        <div className="mt-2 text-xs text-subtle">
                          The event was canceled. The proposal will no longer be reviewed or
                          edited, and new slides cannot be uploaded.
                        </div>
                      ) : effective === 'revision_requested' ? (
                        <div className="mt-2 text-xs text-subtle">
                          The organizers requested changes. Open Details &amp; slides to update
                          the proposal and resubmit it.
                        </div>
                      ) : sub.status === 'revoked' ? (
                        <div className="mt-2 text-xs text-destructive">
                          The organizers revoked this talk from the agenda. The speaker ticket is
                          no longer valid.
                        </div>
                      ) : null}

                      {sub.review_note ? (
                        <div
                          className={`mt-2 text-xs ${
                            sub.status === 'rejected' || sub.status === 'revoked'
                              ? 'note-box-destructive'
                              : 'note-box'
                          }`}
                        >
                          <strong>Review feedback:</strong> {sub.review_note}
                        </div>
                      ) : null}
                    </div>

                    <div className="flex items-center gap-2 flex-wrap">
                      {canViewSpeakerTicket ? (
                        <Link
                          to={`/me/participations/${encodeURIComponent(sub.participation_id)}/ticket`}
                          className="btn btn-outline btn-sm"
                        >
                          <Ticket size={14} aria-hidden="true" />
                          View ticket
                        </Link>
                      ) : null}
                      {canExportSpeakerIcs ? (
                        <Button
                          variant="outline"
                          size="sm"
                          loading={downloadingIcsRowIds.has(sub.id)}
                          onClick={() => onDownloadRowIcs(sub.id, sub.event.id)}
                        >
                          <Calendar size={14} aria-hidden="true" />
                          Add to calendar (.ics)
                        </Button>
                      ) : null}
                      <Link
                        to={`/me/submissions/${sub.id}`}
                        className="btn btn-primary btn-sm"
                      >
                        Details &amp; slides
                      </Link>
                    </div>
                  </div>
                </Card>
              );
            })}
          </div>
          <Pagination meta={subs.meta} onPageChange={onPageChange} />
        </>
      )}
    </div>
  );
}

import { EventPersonName, EventMobileRow } from "../../pages/admin/event-detail/EventListRow";
import { Link } from "react-router-dom";
import { useAdminMobileLayout } from "./useAdminMobileLayout";
import { AdminTableRegion } from "./AdminPage";
import { Button } from "../ui/Button";
import { Badge } from "../ui/Card";
import { EmptyState, LoadingState } from "../ui/Feedback";
import { PaginatedList } from "../ui/PaginatedList";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../ui/shadcn/table";
import {
  computeEffectiveSubmissionStatus,
  formatDateRange,
  formatEventDateTime,
  submissionStatusBadgeTone,
  submissionStatusLabel,
} from "../../lib/format";
import type {
  AdminSpeakerSubmissionSummaryView,
  EventView,
  ListResponse,
} from "../../types/api";

function formatProposalSchedule(submission: AdminSpeakerSubmissionSummaryView) {
  const { session_starts_at: start, session_ends_at: end } = submission;
  return start && end
    ? formatDateRange(start, end)
    : start ? formatEventDateTime(start) : "No time slot set";
}

export function AdminEventSubmissionsTab({
  event,
  submissions,
  subsLoading,
  onPageChange,
}: {
  event: EventView;
  submissions: ListResponse<AdminSpeakerSubmissionSummaryView> | null;
  subsLoading: boolean;
  onPageChange: (page: number) => void;
}) {
  const mobile = useAdminMobileLayout();
  if (subsLoading && !submissions)
    return <LoadingState label="Loading speaker proposals..." />;
  if (!submissions || submissions.data.length === 0)
    return <EmptyState title="No speaker proposals yet." />;
  const state = (sub: AdminSpeakerSubmissionSummaryView) =>
    computeEffectiveSubmissionStatus(
      sub.status,
      sub.event?.status ?? event.status,
      sub.effective_status,
    );
  const actions = (sub: AdminSpeakerSubmissionSummaryView) => {
    const resolvedStatus = sub.event?.status ?? event.status;
    const canReview =
      (sub.status === "pending" || sub.status === "revision_requested") &&
      resolvedStatus === "published";
    const canSchedule =
      sub.status === "approved" && resolvedStatus === "published";
    return (
      <>
        {canSchedule ? (
          <Button asChild variant="outline" size="sm">
            <Link to={`/admin/submissions/${sub.id}#schedule`}>Schedule</Link>
          </Button>
        ) : null}
        <Button
          asChild
          variant={canReview ? "primary" : "secondary"}
          size="sm"
        >
          <Link to={`/admin/submissions/${sub.id}`}>
            {canReview ? "View and review" : "View details"}
          </Link>
        </Button>
      </>
    );
  };
  return (
    <div className="ui-flex-col ui-gap-2">
      <PaginatedList meta={submissions.meta} onPageChange={onPageChange}>
        {mobile ? (
          <div className="ui-flex-col ui-gap-2">
            {submissions.data.map((sub) => (
              <EventMobileRow
                key={sub.id}
                title={<span title={sub.topic_title}>{sub.topic_title}</span>}
                subtitle={<EventPersonName id={sub.applicant.id} name={sub.applicant.name} />}
                status={
                  <Badge tone={submissionStatusBadgeTone(state(sub))}>
                    {submissionStatusLabel(state(sub))}
                  </Badge>
                }
                summary={sub.has_file ? "Has slide file" : "No slide file"}
                details={
                  <div className="ui-flex-col ui-gap-2">
                    <div className="wrap-anywhere">{sub.applicant.email}</div>
                    <div>
                      {sub.status === "approved"
                        ? <><span>{formatProposalSchedule(sub)}</span>{sub.session_room ? <> · <span>{sub.session_room}</span></> : null}</>
                        : `Submitted at ${formatEventDateTime(sub.submitted_at)}`}
                    </div>
                  </div>
                }
                actions={actions(sub)}
              />
            ))}
          </div>
        ) : null}
        {!mobile ? (
          <AdminTableRegion label="Speaker proposals">
            <Table className="table-fixed [&_th]:px-2 [&_td]:px-2 [&_td]:py-1.5">
              <TableHeader>
                <TableRow>
                  <TableHead>Topic</TableHead>
                  <TableHead>Applicant</TableHead>
                  <TableHead>Status</TableHead>
                  <TableHead className="w-16">Slide</TableHead>
                  <TableHead className="w-48">Actions</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {submissions.data.map((sub) => {
                  const schedule = sub.status === "approved" ? formatProposalSchedule(sub) : null;
                  return (
                    <TableRow key={sub.id}>
                      <TableCell className="whitespace-normal font-medium">
                        <div className="truncate" title={sub.topic_title}>{sub.topic_title}</div>
                        {schedule ? (
                          <div
                            className="truncate text-xs font-normal text-text-muted"
                            title={sub.session_room ? [schedule, sub.session_room].join(" · ") : schedule}
                          >
                            <span>{schedule}</span>
                            {sub.session_room ? <> · <span>{sub.session_room}</span></> : null}
                          </div>
                        ) : null}
                      </TableCell>
                      <TableCell className="whitespace-normal">
                        <EventPersonName id={sub.applicant.id} name={sub.applicant.name} />
                        <div className="truncate text-xs text-text-subtle" title={sub.applicant.email}>
                          {sub.applicant.email}
                        </div>
                      </TableCell>
                      <TableCell>
                        <div className="ui-flex ui-flex-col ui-items-start ui-gap-1">
                          <Badge tone={submissionStatusBadgeTone(state(sub))}>
                            {submissionStatusLabel(state(sub))}
                          </Badge>
                        </div>
                      </TableCell>
                      <TableCell>{sub.has_file ? "Has file" : "None"}</TableCell>
                      <TableCell>
                        <div className="ui-flex ui-flex-wrap ui-gap-2">
                          {actions(sub)}
                        </div>
                      </TableCell>
                    </TableRow>
                  );
                })}
              </TableBody>
            </Table>
          </AdminTableRegion>
        ) : null}
      </PaginatedList>
    </div>
  );
}

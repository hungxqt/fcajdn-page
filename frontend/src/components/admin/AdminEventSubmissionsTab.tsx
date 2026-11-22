import { Link } from "react-router-dom";
import { useAdminMobileLayout } from "./useAdminMobileLayout";
import { AdminMobileCard, AdminTableRegion } from "./AdminPage";
import { Button } from "../ui/Button";
import { Badge } from "../ui/Card";
import { EmptyState, LoadingState } from "../ui/Feedback";
import { Pagination } from "../ui/Pagination";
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
  fallbackStatusLabel,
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
  const actions = (sub: AdminSpeakerSubmissionSummaryView, mobile = false) => {
    const resolvedStatus = sub.event?.status ?? event.status;
    const canReview =
      sub.status === "pending" && resolvedStatus === "published";
    const canSchedule =
      sub.status === "approved" && resolvedStatus === "published";
    return (
      <>
        {canSchedule ? (
          <Button asChild variant="outline" size={mobile ? "lg" : "sm"}>
            <Link to={`/admin/submissions/${sub.id}#schedule`}>Schedule</Link>
          </Button>
        ) : null}
        <Button
          asChild
          variant={canReview ? "primary" : "secondary"}
          size={mobile ? "lg" : "sm"}
        >
          <Link to={`/admin/submissions/${sub.id}`}>
            {canReview ? "View and review" : "View details"}
          </Link>
        </Button>
      </>
    );
  };
  return (
    <div className="ui-flex-col ui-gap-4">
      {mobile ? (
        <div className="ui-flex-col ui-gap-4">
          {submissions.data.map((sub) => (
            <AdminMobileCard
              key={sub.id}
              title={sub.topic_title}
              subtitle={`${sub.applicant.name} · ${sub.applicant.email}`}
              status={
                <Badge tone={submissionStatusBadgeTone(state(sub))}>
                  {submissionStatusLabel(state(sub))}
                </Badge>
              }
              summary={sub.has_file ? "Has slide file" : "No slide file"}
              details={
                <div className="ui-flex-col ui-gap-2">
                  <div>
                    {sub.status === "approved"
                      ? sub.session_starts_at
                        ? `${formatDateRange(sub.session_starts_at, sub.session_ends_at ?? sub.session_starts_at)}${sub.session_room ? ` · ${sub.session_room}` : ""}`
                        : "No time slot set"
                      : `Submitted at ${formatEventDateTime(sub.submitted_at)}`}
                  </div>
                  {sub.attendee_fallback &&
                  (sub.attendee_fallback.requested ||
                    sub.attendee_fallback.intent_status !== null) ? (
                    <Badge tone="outline">
                      {fallbackStatusLabel(
                        sub.attendee_fallback.effective_status ??
                          sub.attendee_fallback.intent_status,
                      )}
                    </Badge>
                  ) : null}
                </div>
              }
              actions={actions(sub, true)}
            />
          ))}
        </div>
      ) : null}
      {!mobile ? (
        <AdminTableRegion label="Speaker proposals">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Topic</TableHead>
                <TableHead>Applicant</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Slide</TableHead>
                <TableHead>Actions</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {submissions.data.map((sub) => (
                <TableRow key={sub.id}>
                  <TableCell className="whitespace-normal font-medium">
                    {sub.topic_title}
                    {sub.status === "approved" ? (
                      <div className="pt-1 text-xs font-normal text-text-muted">
                        {sub.session_starts_at ? (
                          <div>
                            {sub.session_ends_at
                              ? formatDateRange(
                                  sub.session_starts_at,
                                  sub.session_ends_at,
                                )
                              : formatEventDateTime(sub.session_starts_at)}
                          </div>
                        ) : (
                          <div>No time slot set</div>
                        )}
                        {sub.session_room ? (
                          <div>{sub.session_room}</div>
                        ) : null}
                      </div>
                    ) : null}
                  </TableCell>
                  <TableCell className="whitespace-normal">
                    {sub.applicant.name}
                    <div className="text-xs text-text-subtle">
                      {sub.applicant.email}
                    </div>
                  </TableCell>
                  <TableCell>
                    <div className="ui-flex ui-flex-col ui-items-start ui-gap-1">
                      <Badge tone={submissionStatusBadgeTone(state(sub))}>
                        {submissionStatusLabel(state(sub))}
                      </Badge>
                      {sub.attendee_fallback &&
                      (sub.attendee_fallback.requested ||
                        sub.attendee_fallback.intent_status !== null) ? (
                        <Badge tone="outline">
                          {fallbackStatusLabel(
                            sub.attendee_fallback.effective_status ??
                              sub.attendee_fallback.intent_status,
                          )}
                        </Badge>
                      ) : null}
                    </div>
                  </TableCell>
                  <TableCell>{sub.has_file ? "Has file" : "None"}</TableCell>
                  <TableCell>
                    <div className="ui-flex ui-flex-wrap ui-gap-2">
                      {actions(sub)}
                    </div>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </AdminTableRegion>
      ) : null}
      <Pagination meta={submissions.meta} onPageChange={onPageChange} />
    </div>
  );
}

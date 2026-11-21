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
    return <LoadingState label="Đang tải đề xuất diễn giả..." />;
  if (!submissions || submissions.data.length === 0)
    return <EmptyState title="Chưa có đề xuất diễn giả." />;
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
            <Link to={`/admin/submissions/${sub.id}#schedule`}>Xếp lịch</Link>
          </Button>
        ) : null}
        <Button
          asChild
          variant={canReview ? "primary" : "secondary"}
          size={mobile ? "lg" : "sm"}
        >
          <Link to={`/admin/submissions/${sub.id}`}>
            {canReview ? "Xem & Duyệt" : "Xem chi tiết"}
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
              summary={sub.has_file ? "Có tệp slide" : "Chưa có tệp slide"}
              details={
                sub.status === "approved"
                  ? sub.session_starts_at
                    ? `${formatDateRange(sub.session_starts_at, sub.session_ends_at ?? sub.session_starts_at)}${sub.session_room ? ` · ${sub.session_room}` : ""}`
                    : "Chưa xếp khung giờ"
                  : `Nộp lúc ${formatEventDateTime(sub.submitted_at)}`
              }
              actions={actions(sub, true)}
            />
          ))}
        </div>
      ) : null}
      {!mobile ? (
        <AdminTableRegion label="Đề xuất diễn giả">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Chủ đề</TableHead>
                <TableHead>Ứng viên</TableHead>
                <TableHead>Trạng thái</TableHead>
                <TableHead>Slide</TableHead>
                <TableHead>Thao tác</TableHead>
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
                          <div>Chưa xếp khung giờ</div>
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
                    <Badge tone={submissionStatusBadgeTone(state(sub))}>
                      {submissionStatusLabel(state(sub))}
                    </Badge>
                  </TableCell>
                  <TableCell>{sub.has_file ? "Có tệp" : "Chưa có"}</TableCell>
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

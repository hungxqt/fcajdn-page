import { Link } from 'react-router-dom';
import { Calendar, MapPin } from 'lucide-react';
import { Badge } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import {
  computeEffectiveSubmissionStatus,
  fallbackStatusLabel,
  formatDateRange,
  formatEventDateTime,
  submissionStatusBadgeTone,
  submissionStatusLabel,
} from '../../lib/format';
import type {
  AdminSpeakerSubmissionSummaryView,
  EventView,
  ListResponse,
} from '../../types/api';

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
  return (
    <div className="flex flex-col gap-4">
      {subsLoading && !submissions ? (
        <LoadingState label="Đang tải đề xuất diễn giả..." />
      ) : !submissions || submissions.data.length === 0 ? (
        <EmptyState title="Chưa có đề xuất diễn giả nào cho sự kiện này" />
      ) : (
        <>
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th scope="col">Chủ đề</th>
                  <th scope="col">Ứng viên</th>
                  <th scope="col">Trạng thái</th>
                  <th scope="col">Slide</th>
                  <th scope="col">Thao tác</th>
                </tr>
              </thead>
              <tbody>
                {submissions.data.map((sub) => {
                  const effectiveStatus = computeEffectiveSubmissionStatus(
                    sub.status,
                    sub.event?.status ?? event.status,
                    sub.effective_status,
                  );
                  const resolvedEventStatus = sub.event?.status ?? event.status;
                  const canReviewSub =
                    sub.status === 'pending' && resolvedEventStatus === 'published';
                  const canScheduleSub =
                    sub.status === 'approved' && resolvedEventStatus === 'published';

                  return (
                    <tr key={sub.id}>
                      <td>
                        <div className="font-medium">{sub.topic_title}</div>
                        {sub.status === 'approved' ? (
                          <div className="flex items-center gap-1 flex-wrap mt-1">
                            {sub.session_starts_at ? (
                              <Badge tone="neutral" className="tabular-nums">
                                <Calendar size={11} aria-hidden="true" />
                                {sub.session_ends_at
                                  ? formatDateRange(sub.session_starts_at, sub.session_ends_at)
                                  : formatEventDateTime(sub.session_starts_at)}
                              </Badge>
                            ) : (
                              <Badge tone="outline">Chưa xếp khung giờ</Badge>
                            )}
                            {sub.session_room ? (
                              <Badge tone="outline">
                                <MapPin size={11} aria-hidden="true" />
                                {sub.session_room}
                              </Badge>
                            ) : null}
                          </div>
                        ) : null}
                      </td>
                      <td>
                        <div>{sub.applicant.name}</div>
                        <div className="text-xs text-subtle">{sub.applicant.email}</div>
                      </td>
                      <td>
                        <div className="flex items-center gap-1 flex-wrap">
                          <Badge tone={submissionStatusBadgeTone(effectiveStatus)}>
                            {submissionStatusLabel(effectiveStatus)}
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
                      </td>
                      <td>
                        <div className="flex items-center gap-1 flex-wrap">
                          <span>{sub.has_file ? 'Có tệp' : 'Chưa có'}</span>
                          {sub.slides_shared_publicly ? (
                            <Badge tone="ink">Đã chia sẻ</Badge>
                          ) : null}
                        </div>
                      </td>
                      <td>
                        <div className="flex items-center gap-2 flex-wrap">
                          {canScheduleSub ? (
                            <Link
                              to={`/admin/submissions/${sub.id}#schedule`}
                              className="btn btn-outline btn-sm"
                            >
                              Xếp lịch
                            </Link>
                          ) : null}
                          <Link
                            to={`/admin/submissions/${sub.id}`}
                            className={
                              canReviewSub
                                ? 'btn btn-primary btn-sm'
                                : 'btn btn-secondary btn-sm'
                            }
                          >
                            {canReviewSub ? 'Xem & Duyệt' : 'Xem chi tiết'}
                          </Link>
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          <Pagination meta={submissions.meta} onPageChange={onPageChange} />
        </>
      )}
    </div>
  );
}

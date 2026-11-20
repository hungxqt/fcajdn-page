import { Link } from 'react-router-dom';
import { PlusCircle } from 'lucide-react';
import { Alert } from '../../../components/ui/Alert';
import { ApplicantAttendanceBadge } from '../../../components/admin/ApplicantAttendanceBadge';
import { Button } from '../../../components/ui/Button';
import { Badge } from '../../../components/ui/Card';
import { EmptyState, LoadingState } from '../../../components/ui/Feedback';
import { Pagination } from '../../../components/ui/Pagination';
import { approveBlockedReasonLabel, computeEffectiveRegistrationStatus, formatEventDateTime,
  formatPendingAge, promotionModeLabel, queueCategoryLabel, registrationStatusBadgeTone,
  registrationStatusLabel } from '../../../lib/format';
import type { AdminRegistrationsQueueModel } from './useAdminRegistrationsQueue';

export function QueueTable({ model }: { model: AdminRegistrationsQueueModel }) {
  const { user, status, result, loading, loadError, approvingId, nowMs, load, updateParam,
    openPriorityOverrideModal, handleQuickApprove, openGrantExtraModal } = model;
  return (
<>
      {loading && !result ? (
        <LoadingState label="Đang tải hàng chờ duyệt tham dự..." />
      ) : loadError ? (
        <Alert
          tone="destructive"
          title="Không tải được hàng chờ duyệt"
          action={
            <Button size="sm" variant="secondary" onClick={load}>
              Thử lại
            </Button>
          }
        >
          {loadError}
        </Alert>
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title={
            status === 'pending'
              ? 'Không có đơn đăng ký chờ duyệt'
              : 'Không có đơn đăng ký nào trong mục này'
          }
          description="Khi có người dùng nộp đơn hoặc bộ lọc thay đổi, danh sách sẽ hiển thị tại đây."
        />
      ) : (
        <>
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th scope="col">Người nộp &amp; Ưu tiên</th>
                  <th scope="col">Sự kiện &amp; Sức chứa</th>
                  <th scope="col">Lý do tham gia</th>
                  <th scope="col">Thời gian &amp; Tuổi đơn</th>
                  <th scope="col">Trạng thái</th>
                  <th scope="col">Thao tác</th>
                </tr>
              </thead>
              <tbody>
                {result.data.map((item) => {
                  const effectiveStatus = computeEffectiveRegistrationStatus(
                    item.status,
                    item.event.status,
                    item.event.starts_at,
                    item.effective_status,
                    nowMs,
                  );
                  const eventStartsMs = new Date(item.event.starts_at).getTime();
                  const isPastOrInactiveEvent =
                    effectiveStatus === 'application_expired' ||
                    effectiveStatus === 'waitlist_expired' ||
                    effectiveStatus === 'event_completed' ||
                    effectiveStatus === 'event_cancelled' ||
                    item.event.status !== 'published' ||
                    (Number.isFinite(eventStartsMs) && eventStartsMs <= nowMs);

                  // Past/started/completed/cancelled events NEVER show stalled warnings
                  const isStalledLive = Boolean(
                    item.is_stalled && item.status === 'pending' && !isPastOrInactiveEvent,
                  );
                  const livePendingAge =
                    !isPastOrInactiveEvent && item.status === 'pending'
                      ? formatPendingAge(item.pending_age_seconds)
                      : null;

                  const resolvedCategory =
                    item.queue_category ??
                    (item.extra_slot || item.capacity_source === 'targeted_extra'
                      ? 'targeted_extra'
                      : item.application?.waitlisted_at
                        ? 'promoted_waitlist'
                        : 'direct_pending');
                  const promoModeText = promotionModeLabel(item.application?.promotion_mode);

                  const blockedMsg = approveBlockedReasonLabel(item.review.approve_blocked_reason);
                  const rawReason = item.application?.reason?.trim();
                  const reasonChars = rawReason ? Array.from(rawReason) : [];
                  const reasonPreview =
                    reasonChars.length > 100
                      ? `${reasonChars.slice(0, 100).join('')}…`
                      : rawReason;

                  const isPendingRow = item.status === 'pending';
                  const canApproveWithOverride = Boolean(
                    isPendingRow &&
                      !isPastOrInactiveEvent &&
                      !item.review.can_approve &&
                      item.review.can_approve_with_priority_override,
                  );
                  const hasActiveExtraAllocation =
                    item.extra_slot?.effective_status === 'allocated' ||
                    item.extra_slot?.status === 'allocated' ||
                    resolvedCategory === 'targeted_extra';
                  const canGrantExtraRow = Boolean(
                    isPendingRow &&
                      !isPastOrInactiveEvent &&
                      item.applicant.status === 'active' &&
                      user?.id !== item.applicant.id &&
                      !hasActiveExtraAllocation,
                  );

                  const pastRowExplanation = isPendingRow
                    ? effectiveStatus === 'application_expired'
                      ? 'Sự kiện đã bắt đầu — không thể duyệt hoặc cấp suất bổ sung (có thể Từ chối ở trang chi tiết).'
                      : effectiveStatus === 'event_completed'
                        ? 'Sự kiện đã kết thúc — không thể duyệt hoặc từ chối.'
                        : effectiveStatus === 'event_cancelled'
                          ? 'Sự kiện đã hủy — đơn không còn hiệu lực xử lý.'
                          : null
                    : null;

                  return (
                    <tr key={item.id}>
                      <td>
                        <div className="font-medium">{item.applicant.name}</div>
                        <div className="text-xs text-muted">{item.applicant.email}</div>
                        <div className="mt-1 pill-balance-row">
                          {!isPastOrInactiveEvent &&
                          isPendingRow &&
                          typeof item.priority_rank === 'number' ? (
                            <Badge tone="ink" className="tabular-nums">
                              Hạng #{item.priority_rank}
                            </Badge>
                          ) : null}
                          <Badge
                            tone={resolvedCategory === 'targeted_extra' ? 'ink' : 'outline'}
                          >
                            {queueCategoryLabel(resolvedCategory)}
                            {resolvedCategory === 'promoted_waitlist' &&
                            item.application?.original_waitlist_position
                              ? ` (#${item.application.original_waitlist_position})`
                              : ''}
                          </Badge>
                          {resolvedCategory === 'promoted_waitlist' && promoModeText ? (
                            <Badge tone="neutral">{promoModeText}</Badge>
                          ) : null}
                          {item.application?.source_type === 'speaker_fallback' ? (
                            <Badge tone="outline">Dự phòng diễn giả</Badge>
                          ) : null}
                          {item.application?.approval_priority_overridden ? (
                            <Badge tone="outline">Đã override ưu tiên</Badge>
                          ) : null}
                          <ApplicantAttendanceBadge
                            applicantId={item.applicant.id}
                            attendance={item.applicant_attendance}
                          />
                          {item.applicant.status !== 'active' ? (
                            <Badge tone="destructive">
                              {item.applicant.status === 'deactivated'
                                ? 'Tài khoản đã đóng'
                                : 'Tài khoản bị khóa'}
                            </Badge>
                          ) : null}
                        </div>
                      </td>
                      <td>
                        <Link
                          to={`/admin/events/${item.event.id}`}
                          className="font-medium link-underline"
                        >
                          {item.event.title}
                        </Link>
                        <div className="text-xs text-muted tabular-nums mt-1">
                          Đã duyệt: {item.event.registered_count}/{item.event.capacity} · Còn{' '}
                          {item.event.seats_remaining} chỗ
                          {(item.event.extra_registered_count ?? 0) > 0
                            ? ` (+${item.event.extra_registered_count} bổ sung)`
                            : ''}
                        </div>
                      </td>
                      <td className="text-xs text-muted cell-max-280">
                        {reasonPreview || 'Đăng ký trực tiếp (phiên bản trước)'}
                      </td>
                      <td className="text-xs text-muted tabular-nums">
                        <div>{formatEventDateTime(item.applied_at)}</div>
                        {livePendingAge ? (
                          <div className="mt-1">Chờ duyệt: {livePendingAge}</div>
                        ) : null}
                        {isStalledLive ? (
                          <div className="mt-1">
                            <Badge tone="destructive">Quá hạn xét duyệt</Badge>
                          </div>
                        ) : null}
                      </td>
                      <td>
                        <Badge tone={registrationStatusBadgeTone(effectiveStatus)}>
                          {registrationStatusLabel(effectiveStatus, item.status)}
                        </Badge>
                      </td>
                      <td>
                        <div className="flex flex-col gap-2 cell-min-150">
                          <div className="flex flex-wrap items-center gap-2">
                            {isPendingRow && item.event.status === 'published' ? (
                              canApproveWithOverride ? (
                                <Button
                                  size="sm"
                                  variant="outline"
                                  disabled={approvingId !== null}
                                  onClick={() => openPriorityOverrideModal(item)}
                                >
                                  Duyệt vượt thứ tự
                                </Button>
                              ) : (
                                <Button
                                  size="sm"
                                  variant="primary"
                                  disabled={
                                    !item.review.can_approve ||
                                    isPastOrInactiveEvent ||
                                    approvingId !== null
                                  }
                                  loading={approvingId === item.id}
                                  title={blockedMsg ?? pastRowExplanation ?? undefined}
                                  onClick={() => handleQuickApprove(item)}
                                >
                                  Duyệt nhanh
                                </Button>
                              )
                            ) : null}
                            {canGrantExtraRow ? (
                              <Button
                                size="sm"
                                variant="secondary"
                                disabled={approvingId !== null}
                                onClick={() => openGrantExtraModal(item)}
                              >
                                <PlusCircle size={13} aria-hidden="true" />
                                Cấp suất bổ sung
                              </Button>
                            ) : null}
                            <Link
                              to={`/admin/registrations/${item.id}`}
                              className="btn btn-outline btn-sm"
                            >
                              Xem &amp; xử lý
                            </Link>
                          </div>
                          {pastRowExplanation ? (
                            <span className="text-xs text-muted">{pastRowExplanation}</span>
                          ) : isPendingRow &&
                            item.event.status === 'published' &&
                            !item.review.can_approve &&
                            blockedMsg ? (
                            <span className="text-xs text-muted">{blockedMsg}</span>
                          ) : null}
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          <Pagination
            meta={result.meta}
            onPageChange={(nextPage) => updateParam({ page: String(nextPage) })}
          />
        </>
      )}
</>
  );
}

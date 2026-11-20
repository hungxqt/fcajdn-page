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
  fallbackStatusLabel,
  formatEventDateTime,
  speakerApplicationStatusLabel,
  submissionStatusBadgeTone,
} from '../../lib/format';
import type { ListResponse, SpeakerSubmissionView } from '../../types/api';

export type SubmissionTimeFilter = 'all' | 'upcoming' | 'past';

export type SubmissionSortOption =
  | '-submitted_at'
  | 'submitted_at'
  | 'event_starts_at'
  | '-event_starts_at';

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
  return (
    <div className="flex flex-col gap-4">
      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <NativeSelect
            aria-label="Lọc trạng thái đề xuất"
            className="w-auto"
            value={subStatus}
            onChange={(e) => onStatusChange(e.target.value)}
          >
            <option value="all">Tất cả trạng thái</option>
            <option value="pending">Chờ duyệt</option>
            <option value="revision_requested">Cần chỉnh sửa</option>
            <option value="approved">Đã duyệt</option>
            <option value="rejected">Bị từ chối</option>
            <option value="withdrawn">Đã rút</option>
            <option value="revoked">Đã thu hồi</option>
          </NativeSelect>

          <NativeSelect
            aria-label="Lọc thời gian sự kiện"
            className="w-auto"
            value={subTime}
            onChange={(e) => onTimeChange(e.target.value as SubmissionTimeFilter)}
          >
            <option value="all">Tất cả thời gian</option>
            <option value="upcoming">Sự kiện sắp tới</option>
            <option value="past">Sự kiện đã qua</option>
          </NativeSelect>

          <NativeSelect
            aria-label="Sắp xếp đề xuất"
            className="w-auto"
            value={subSort}
            onChange={(e) => onSortChange(e.target.value as SubmissionSortOption)}
          >
            <option value="-submitted_at">Mới nộp nhất trước</option>
            <option value="submitted_at">Nộp sớm nhất trước</option>
            <option value="event_starts_at">Sự kiện gần nhất</option>
            <option value="-event_starts_at">Sự kiện xa nhất</option>
          </NativeSelect>
        </div>
      </Card>

      {subsError ? <Alert tone="destructive">{subsError}</Alert> : null}

      {subsLoading && !subs ? (
        <LoadingState label="Đang tải danh sách đề xuất diễn giả..." />
      ) : !subs || subs.data.length === 0 ? (
        hasSubFilter ? (
          <EmptyState
            title="Không có đề xuất diễn giả phù hợp bộ lọc"
            description="Thử thay đổi bộ lọc trạng thái hoặc khoảng thời gian sự kiện."
            action={
              <Button variant="outline" onClick={onResetFilters}>
                Xóa bộ lọc
              </Button>
            }
          />
        ) : (
          <EmptyState
            title="Chưa có đề xuất diễn giả nào"
            description="Chọn một sự kiện đang mở cổng đăng ký diễn giả để gửi chủ đề chia sẻ của bạn."
            action={
              <Link to="/events" className="btn btn-primary">
                Tìm sự kiện mở cổng diễn giả
              </Link>
            }
          />
        )
      ) : (
        <>
          <div className="flex flex-col gap-3">
            {subs.data.map((sub) => {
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
                        <Badge tone={submissionStatusBadgeTone(effective)}>
                          {speakerApplicationStatusLabel(effective)}
                        </Badge>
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
                          Nộp lúc {formatEventDateTime(sub.submitted_at)}
                        </span>
                      </div>

                      <Link
                        to={`/me/submissions/${sub.id}`}
                        className="participation-item-title"
                      >
                        {sub.topic_title}
                      </Link>

                      <div className="text-sm text-muted mt-1">
                        Sự kiện: <strong>{sub.event.title}</strong> ·{' '}
                        <span className="tabular-nums">
                          {formatEventDateTime(sub.event.starts_at)}
                        </span>
                      </div>

                      {(sub.status === 'pending' || sub.status === 'revision_requested') &&
                      effective === 'event_completed' ? (
                        <div className="mt-2 text-xs text-subtle">
                          Sự kiện đã kết thúc khi đề xuất đang chờ xử lý — không thể chỉnh sửa,
                          rút hoặc tải slide mới; slide hiện có (nếu còn trong thời hạn lưu trữ)
                          vẫn có thể tải xuống.
                        </div>
                      ) : (sub.status === 'pending' || sub.status === 'revision_requested') &&
                        effective === 'event_cancelled' ? (
                        <div className="mt-2 text-xs text-subtle">
                          Sự kiện đã bị hủy — đề xuất không còn hiệu lực xét duyệt, chỉnh sửa
                          hoặc tải slide mới.
                        </div>
                      ) : effective === 'revision_requested' ? (
                        <div className="mt-2 text-xs text-subtle">
                          Ban tổ chức yêu cầu chỉnh sửa — hãy mở Chi tiết &amp; Slide để cập
                          nhật nội dung và gửi duyệt lại.
                        </div>
                      ) : sub.status === 'revoked' ? (
                        <div className="mt-2 text-xs text-destructive">
                          Bài trình bày đã bị Ban tổ chức thu hồi khỏi chương trình và vé diễn
                          giả không còn hiệu lực.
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
                          <strong>Phản hồi xét duyệt:</strong> {sub.review_note}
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
                          Xem vé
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
                          Tải lịch (.ics)
                        </Button>
                      ) : null}
                      <Link
                        to={`/me/submissions/${sub.id}`}
                        className="btn btn-primary btn-sm"
                      >
                        Chi tiết &amp; Slide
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

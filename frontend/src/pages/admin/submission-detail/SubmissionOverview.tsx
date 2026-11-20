import { Link } from 'react-router-dom';
import { Clock, Download, FileText } from 'lucide-react';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { Badge, Card } from '../../../components/ui/Card';
import { SafeMarkdown } from '../../../components/ui/SafeMarkdown';
import { FallbackStatus } from '../../../components/submissions/FallbackStatus';
import {
  formatEventDateTime,
  formatFileSize,
  submissionStatusBadgeTone,
  submissionStatusLabel,
} from '../../../lib/format';
import type { SubmissionDetailController } from './useSubmissionDetailPage';
import type { SubmissionDetailDerived } from './derived';

export function SubmissionOverview({
  controller: c,
  derived: d,
}: {
  controller: SubmissionDetailController;
  derived: SubmissionDetailDerived;
}) {
  const { submission, actionError, actionSuccess, downloadUrl, downloadingSlide, handleDownloadSlide } = c;
  const { effective, isEventPublished, isPendingOrRevision, isSelfSubmission } = d;
  if (!submission) return null;
  return (
    <>
    <div className="flex items-center justify-between gap-3 flex-wrap">
      <Link to="/admin/review" className="text-sm text-subtle link-underline">
        ← Hàng chờ duyệt diễn giả
      </Link>
      <Link
        to={`/admin/events/${submission.event.id}`}
        className="text-sm text-subtle link-underline"
      >
        Xem sự kiện: {submission.event.title}
      </Link>
    </div>

    {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
    {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}

    {isPendingOrRevision && submission.event.status === 'completed' ? (
      <Alert tone="info" title="Sự kiện đã kết thúc — Không thể xét duyệt">
        Đề xuất này đang ở trạng thái chờ xử lý nhưng sự kiện đã kết thúc (trạng thái hiệu lực:{' '}
        <strong>{submissionStatusLabel(effective)}</strong>), nên không thể phê duyệt, yêu cầu
        chỉnh sửa hoặc từ chối. Tệp slide đính kèm (nếu còn trong thời hạn lưu trữ) vẫn có thể tải
        xuống.
      </Alert>
    ) : isPendingOrRevision && submission.event.status === 'cancelled' ? (
      <Alert tone="warning" title="Sự kiện đã bị hủy — Không thể xét duyệt">
        Sự kiện đã bị hủy (trạng thái hiệu lực:{' '}
        <strong>{submissionStatusLabel(effective)}</strong>), nên đề xuất này không còn hiệu lực
        xét duyệt. Tệp slide đính kèm (nếu còn trong thời hạn lưu trữ) vẫn có thể tải xuống.
      </Alert>
    ) : null}

    {isSelfSubmission && isEventPublished && isPendingOrRevision ? (
      <Alert tone="warning" title="Chính sách không tự xét duyệt">
        Bạn là tác giả của đề xuất này nên không thể tự phê duyệt, yêu cầu chỉnh sửa hoặc từ chối.
        Vui lòng nhờ một Quản trị viên khác xét duyệt.
      </Alert>
    ) : null}

    <Card>
      <div className="flex items-start justify-between gap-4 flex-wrap">
        <div>
          <div className="flex items-center gap-2 flex-wrap">
            <Badge tone={submissionStatusBadgeTone(effective)}>
              {submissionStatusLabel(effective)}
            </Badge>
            {submission.estimated_duration_minutes ? (
              <Badge tone="outline" className="tabular-nums">
                <Clock size={12} aria-hidden="true" />
                {submission.estimated_duration_minutes} phút
              </Badge>
            ) : null}
          </div>
          <h1 className="page-title mt-3">{submission.topic_title}</h1>
          <p className="page-subtitle">
            Sự kiện: <strong>{submission.event.title}</strong> · Bắt đầu{' '}
            {formatEventDateTime(submission.event.starts_at)}
          </p>
        </div>
      </div>

      <hr className="divider" />

      <div className="grid-2">
        <div>
          <div className="text-xs font-semibold text-subtle uppercase">Ứng viên diễn giả</div>
          <div className="font-semibold mt-1">{submission.applicant.name}</div>
          <div className="text-sm text-muted">{submission.applicant.email}</div>
        </div>
        <div className="text-xs text-subtle tabular-nums">
          <div>Nộp lúc: {formatEventDateTime(submission.submitted_at)}</div>
          <div className="mt-1">Cập nhật: {formatEventDateTime(submission.updated_at)}</div>
        </div>
      </div>

      <div className="flex flex-col gap-4 mt-5">
        <div>
          <div className="text-xs font-semibold text-subtle uppercase">Mô tả chủ đề</div>
          {submission.topic_description ? (
            <SafeMarkdown content={submission.topic_description} className="mt-1" />
          ) : (
            <p className="mt-1 text-muted m-0">Không có mô tả.</p>
          )}
        </div>

        <div>
          <div className="text-xs font-semibold text-subtle uppercase">Giới thiệu diễn giả (Bio)</div>
          <p className="mt-1 pre-line m-0">
            {submission.speaker_bio || 'Chưa cung cấp.'}
          </p>
        </div>

        {submission.tags.length > 0 ? (
          <div className="tag-list">
            {submission.tags.map((tag) => (
              <Badge key={tag} tone="outline">
                #{tag}
              </Badge>
            ))}
          </div>
        ) : null}

        {submission.notes_to_admin ? (
          <div className="card card-compact bg-sidebar">
            <div className="text-xs font-semibold text-subtle uppercase">
              Ghi chú nội bộ từ ứng viên
            </div>
            <p className="mt-1 pre-line m-0">{submission.notes_to_admin}</p>
          </div>
        ) : null}
        <FallbackStatus fallback={submission.attendee_fallback} audience="admin" />
      </div>
    </Card>

    <Card>
      <h2 className="section-title">Slide thuyết trình đính kèm</h2>
      {submission.file ? (
        <div className="flex items-center justify-between gap-4 flex-wrap">
          <div className="flex items-start gap-3">
            <FileText size={20} className="icon-inline-top" aria-hidden="true" />
            <div>
              <div className="font-medium">{submission.file.original_filename}</div>
              <div className="text-xs text-subtle mt-1 tabular-nums">
                {submission.file.file_kind.toUpperCase()}
                {submission.file.size_bytes != null
                  ? ` · ${formatFileSize(submission.file.size_bytes)}`
                  : ''}
                {submission.file.completed_at
                  ? ` · Hoàn tất ${formatEventDateTime(submission.file.completed_at)}`
                  : ''}
                {` · Trạng thái: ${submission.file.status}`}
              </div>
              {downloadUrl ? (
                <div className="mt-2 text-xs">
                  <a
                    href={downloadUrl}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="link-underline font-medium"
                  >
                    Mở liên kết tải xuống trực tiếp
                  </a>
                </div>
              ) : null}
            </div>
          </div>

          <Button variant="outline" loading={downloadingSlide} onClick={handleDownloadSlide}>
            <Download size={15} />
            Tải slide xuống
          </Button>
        </div>
      ) : (
        <p className="text-muted m-0">Ứng viên chưa tải lên slide cho đề xuất này.</p>
      )}
    </Card>
    </>
  );
}

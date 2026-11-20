import { Link } from 'react-router-dom';
import { AlertTriangle, Check, Edit3, X } from 'lucide-react';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { Card } from '../../../components/ui/Card';
import { TextareaField } from '../../../components/ui/FormFields';
import { formatEventDateTime, submissionStatusLabel } from '../../../lib/format';
import type { SubmissionDetailController } from './useSubmissionDetailPage';
import type { SubmissionDetailDerived } from './derived';

export function SubmissionReviewPanels({
  controller: c,
  derived: d,
}: {
  controller: SubmissionDetailController;
  derived: SubmissionDetailDerived;
}) {
  const { submission, setRevokeNote, setRevokeNoteError, setRevokeOpen, approveNote, setApproveNote,
    reviewing, handleApprove, changesNote, setChangesNote, changesNoteError, setChangesNoteError,
    handleRequestChanges, rejectNote, setRejectNote, rejectNoteError, setRejectNoteError, handleReject } = c;
  const {
    canShowRevoke,
    isSelfSubmission,
    effective,
    canReview,
    canRequestChanges,
    isPendingOrRevision,
    isEventPublished,
  } = d;
  if (!submission) return null;
  return (
    <>
    {submission.status !== 'pending' ? (
      <Card>
        <h2 className="section-title">Kết quả xét duyệt</h2>
        <div className="text-sm text-muted">
          Trạng thái: <strong>{submissionStatusLabel(effective)}</strong>
          {submission.reviewed_by ? ` · Xử lý bởi ${submission.reviewed_by.name}` : ''}
          {submission.reviewed_at
            ? ` lúc ${formatEventDateTime(submission.reviewed_at)}`
            : ''}
        </div>
        {submission.review_note ? (
          <Alert
            tone={
              submission.status === 'rejected' || submission.status === 'revoked'
                ? 'destructive'
                : submission.status === 'revision_requested'
                  ? 'warning'
                  : 'info'
            }
            className="mt-3"
          >
            {submission.review_note}
          </Alert>
        ) : null}
      </Card>
    ) : null}

    {canShowRevoke ? (
      <Card className="danger-zone-card">
        <h2 className="section-title">Thu hồi bài trình bày</h2>
        <p className="text-sm text-muted">
          Thao tác khẩn cấp trước khi sự kiện bắt đầu: gỡ bài trình bày khỏi chương trình sự kiện
          công khai, giảm bộ đếm diễn giả đã duyệt và vô hiệu hóa vé check-in của phiên này.
        </p>
        {isSelfSubmission ? (
          <Alert tone="info">
            Bạn là tác giả của đề xuất này nên không thể tự thu hồi với tư cách Quản trị viên. Hãy
            mở{' '}
            <Link to={`/me/submissions/${submission.id}`} className="link-underline font-medium">
              hồ sơ diễn giả của bạn
            </Link>{' '}
            để tự rút đề xuất hoặc nhờ một Quản trị viên khác xử lý.
          </Alert>
        ) : (
          <Button
            variant="destructive-outline"
            onClick={() => {
              setRevokeNote('');
              setRevokeNoteError(null);
              setRevokeOpen(true);
            }}
          >
            <AlertTriangle size={14} aria-hidden="true" />
            Thu hồi bài trình bày
          </Button>
        )}
      </Card>
    ) : null}

    {isPendingOrRevision && !isEventPublished ? (
      <Card>
        <h2 className="section-title">Trạng thái xét duyệt</h2>
        <div className="text-sm text-muted">
          Trạng thái hiệu lực: <strong>{submissionStatusLabel(effective)}</strong>
        </div>
        <p className="text-sm text-subtle mt-2 m-0">
          {submission.event.status === 'completed'
            ? 'Sự kiện đã kết thúc nên các thao tác phê duyệt và từ chối đề xuất đã bị vô hiệu hóa.'
            : submission.event.status === 'cancelled'
              ? 'Sự kiện đã bị hủy nên các thao tác phê duyệt và từ chối đề xuất đã bị vô hiệu hóa.'
              : 'Sự kiện hiện chưa ở trạng thái đang mở để xét duyệt đề xuất.'}
        </p>
      </Card>
    ) : isPendingOrRevision && isEventPublished ? (
      <div className={submission.status === 'pending' ? 'grid-3' : 'grid-2'}>
        <Card>
          <h2 className="section-title">Phê duyệt đề xuất</h2>
          <p className="text-sm text-muted">
            Khi phê duyệt, chủ đề và diễn giả sẽ xuất hiện trong Chương trình sự kiện công khai.
          </p>
          <TextareaField
            id="approve-note"
            label="Ghi chú duyệt (tùy chọn)"
            placeholder="Lời nhắn hoặc hướng dẫn chuẩn bị cho diễn giả..."
            value={approveNote}
            onChange={(e) => setApproveNote(e.target.value)}
          />
          <div className="mt-4">
            <Button
              disabled={!canReview || reviewing !== null}
              loading={reviewing === 'approve'}
              onClick={handleApprove}
            >
              <Check size={15} />
              Phê duyệt diễn giả
            </Button>
          </div>
        </Card>

        {submission.status === 'pending' ? (
          <Card>
            <h2 className="section-title">Yêu cầu chỉnh sửa</h2>
            <p className="text-sm text-muted">
              Chuyển đề xuất sang trạng thái <strong>Cần chỉnh sửa</strong> để ứng viên cập nhật nội
              dung hoặc slide và gửi duyệt lại trước khi sự kiện bắt đầu.
            </p>
            {submission.attendee_fallback?.intent_status === 'requested' ? (
              <Alert tone="info" className="mb-3">
                Nguyện vọng dự phòng tham dự của ứng viên vẫn được giữ nguyên trong thời gian chỉnh
                sửa.
              </Alert>
            ) : null}
            <TextareaField
              id="request-changes-note"
              label="Nội dung yêu cầu chỉnh sửa"
              required
              placeholder="VD: Vui lòng bổ sung mục tiêu học tập và cập nhật slide minh họa kiến trúc..."
              value={changesNote}
              onChange={(e) => {
                setChangesNote(e.target.value);
                if (changesNoteError) setChangesNoteError(null);
              }}
              error={changesNoteError ?? undefined}
            />
            <div className="mt-4">
              <Button
                variant="outline"
                disabled={!canRequestChanges || reviewing !== null}
                loading={reviewing === 'request_changes'}
                onClick={handleRequestChanges}
              >
                <Edit3 size={15} aria-hidden="true" />
                Yêu cầu chỉnh sửa
              </Button>
            </div>
          </Card>
        ) : null}

        <Card>
          <h2 className="section-title">Từ chối đề xuất</h2>
          <p className="text-sm text-muted">
            Cần nhập lý do rõ ràng để ứng viên nắm được phản hồi xét duyệt.
          </p>
          {submission.attendee_fallback?.intent_status === 'requested' ? (
            <Alert tone="info" className="mb-3">
              Ứng viên đã đăng ký dự phòng tham dự. Khi từ chối, hệ thống tự tạo đơn tham dự chờ
              xét duyệt (hoặc đưa vào danh sách chờ nếu sự kiện đã đủ chỗ). Đơn đó vẫn cần được
              phê duyệt riêng.
            </Alert>
          ) : null}
          <TextareaField
            id="reject-note"
            label="Lý do từ chối"
            required
            placeholder="VD: Chủ đề chưa phù hợp với trọng tâm kỹ thuật của sự kiện lần này..."
            value={rejectNote}
            onChange={(e) => {
              setRejectNote(e.target.value);
              if (rejectNoteError) setRejectNoteError(null);
            }}
            error={rejectNoteError ?? undefined}
          />
          <div className="mt-4">
            <Button
              variant="destructive"
              disabled={!canReview || reviewing !== null}
              loading={reviewing === 'reject'}
              onClick={handleReject}
            >
              <X size={15} />
              Từ chối đề xuất
            </Button>
          </div>
        </Card>
      </div>
    ) : null}
    </>
  );
}

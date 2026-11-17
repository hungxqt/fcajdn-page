import { useCallback, useEffect, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { Check, Clock, Download, FileText, X } from 'lucide-react';
import { Badge, Card } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { TextareaField } from '../../components/ui/FormFields';
import { LoadingState } from '../../components/ui/Feedback';
import { FallbackStatus } from '../../components/submissions/FallbackStatus';
import { useAuth } from '../../context/AuthContext';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  computeEffectiveSubmissionStatus,
  formatEventDateTime,
  formatFileSize,
  submissionStatusBadgeTone,
  submissionStatusLabel,
} from '../../lib/format';
import {
  extractPresignedDownloadUrl,
  getAdminSubmissionFileDownloadUrl,
} from '../../lib/submissionFilesApi';
import type { AdminSpeakerSubmissionView } from '../../types/api';

export function AdminSubmissionDetailPage() {
  const { submissionId } = useParams<{ submissionId: string }>();
  const { user } = useAuth();

  const [submission, setSubmission] = useState<AdminSpeakerSubmissionView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  const [approveNote, setApproveNote] = useState('');
  const [rejectNote, setRejectNote] = useState('');
  const [rejectNoteError, setRejectNoteError] = useState<string | null>(null);
  const [reviewing, setReviewing] = useState<'approve' | 'reject' | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);

  const [downloadingSlide, setDownloadingSlide] = useState(false);
  const [downloadUrl, setDownloadUrl] = useState<string | null>(null);

  const loadDetail = useCallback(async () => {
    if (!submissionId) return;
    await Promise.resolve();
    setLoading(true);
    setLoadError(null);
    try {
      const sub = await apiFetch<AdminSpeakerSubmissionView>(
        `/api/v1/admin/speaker-submissions/${encodeURIComponent(submissionId)}`,
      );
      setSubmission(sub);
    } catch (err) {
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      setLoading(false);
    }
  }, [submissionId]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadDetail();
    });
    return () => {
      active = false;
    };
  }, [loadDetail]);

  const handleDownloadSlide = async () => {
    if (!submission?.file) return;
    setDownloadingSlide(true);
    setActionError(null);
    try {
      const res = await getAdminSubmissionFileDownloadUrl(submission.id, submission.file.id);
      const url = extractPresignedDownloadUrl(res);
      if (!url) throw new Error('Không nhận được liên kết tải xuống.');
      setDownloadUrl(url);
      window.open(url, '_blank', 'noopener,noreferrer');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setDownloadingSlide(false);
    }
  };

  const handleApprove = async () => {
    if (!submission) return;
    setReviewing('approve');
    setActionError(null);
    setActionSuccess(null);
    try {
      const note = approveNote.trim();
      const updated = await apiFetch<AdminSpeakerSubmissionView>(
        `/api/v1/admin/speaker-submissions/${encodeURIComponent(submission.id)}/approve`,
        {
          method: 'POST',
          // Backend ValidJson requires a JSON object body even when review_note is omitted.
          body: note ? { review_note: note } : {},
        },
      );
      setSubmission(updated);
      setActionSuccess('Đã phê duyệt đề xuất diễn giả. Bài nói đã được đưa lên chương trình công khai.');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setReviewing(null);
    }
  };

  const handleReject = async () => {
    if (!submission) return;
    const note = rejectNote.trim();
    if (!note || note.length > 1000) {
      setRejectNoteError('Vui lòng nhập lý do từ chối (từ 1 đến 1000 ký tự).');
      return;
    }
    setRejectNoteError(null);
    setReviewing('reject');
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await apiFetch<AdminSpeakerSubmissionView>(
        `/api/v1/admin/speaker-submissions/${encodeURIComponent(submission.id)}/reject`,
        {
          method: 'POST',
          body: { review_note: note },
        },
      );
      setSubmission(updated);
      setActionSuccess('Đã từ chối đề xuất diễn giả và lưu phản hồi cho ứng viên.');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setReviewing(null);
    }
  };

  if (loading && !submission) {
    return <LoadingState label="Đang tải hồ sơ đề xuất diễn giả..." />;
  }

  if (loadError || !submission) {
    return <Alert tone="destructive">{loadError || 'Không tìm thấy đề xuất.'}</Alert>;
  }

  const effective = computeEffectiveSubmissionStatus(
    submission.status,
    submission.event.status,
    submission.effective_status,
  );
  const isSelfSubmission = user?.id === submission.applicant.id;
  const isEventPublished = submission.event.status === 'published';
  const canReview =
    submission.status === 'pending' && isEventPublished && !isSelfSubmission;

  return (
    <div className="flex flex-col gap-5">
      <div className="flex items-center justify-between gap-3 flex-wrap">
        <Link to="/admin/review" className="text-sm text-subtle" style={{ textDecoration: 'underline' }}>
          ← Hàng chờ duyệt diễn giả
        </Link>
        <Link
          to={`/admin/events/${submission.event.id}`}
          className="text-sm text-subtle"
          style={{ textDecoration: 'underline' }}
        >
          Xem sự kiện: {submission.event.title}
        </Link>
      </div>

      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}

      {submission.status === 'pending' && submission.event.status === 'completed' ? (
        <Alert tone="info" title="Sự kiện đã kết thúc — Không thể xét duyệt">
          Đề xuất này đang ở trạng thái chờ duyệt nhưng sự kiện đã kết thúc (trạng thái hiệu lực:{' '}
          <strong>{submissionStatusLabel(effective)}</strong>), nên không thể phê duyệt hoặc từ
          chối. Tệp slide đính kèm (nếu còn trong thời hạn lưu trữ) vẫn có thể tải xuống.
        </Alert>
      ) : submission.status === 'pending' && submission.event.status === 'cancelled' ? (
        <Alert tone="warning" title="Sự kiện đã bị hủy — Không thể xét duyệt">
          Sự kiện đã bị hủy (trạng thái hiệu lực:{' '}
          <strong>{submissionStatusLabel(effective)}</strong>), nên đề xuất đang chờ duyệt không
          còn hiệu lực xét duyệt. Tệp slide đính kèm (nếu còn trong thời hạn lưu trữ) vẫn có thể
          tải xuống.
        </Alert>
      ) : null}

      {isSelfSubmission && isEventPublished && submission.status === 'pending' ? (
        <Alert tone="warning" title="Chính sách không tự xét duyệt">
          Bạn là tác giả của đề xuất này nên không thể tự phê duyệt hoặc từ chối. Vui lòng nhờ một Quản trị viên khác xét duyệt.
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
            <p className="mt-1" style={{ marginBottom: 0, whiteSpace: 'pre-line' }}>
              {submission.topic_description || 'Không có mô tả.'}
            </p>
          </div>

          <div>
            <div className="text-xs font-semibold text-subtle uppercase">Giới thiệu diễn giả (Bio)</div>
            <p className="mt-1" style={{ marginBottom: 0, whiteSpace: 'pre-line' }}>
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
            <div
              className="card card-compact"
              style={{ background: 'var(--bg-sidebar)' }}
            >
              <div className="text-xs font-semibold text-subtle uppercase">
                Ghi chú nội bộ từ ứng viên
              </div>
              <p className="mt-1" style={{ marginBottom: 0, whiteSpace: 'pre-line' }}>
                {submission.notes_to_admin}
              </p>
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
              <FileText size={20} style={{ marginTop: 2 }} aria-hidden="true" />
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
                      style={{ textDecoration: 'underline', fontWeight: 500 }}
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
          <p className="text-muted" style={{ margin: 0 }}>
            Ứng viên chưa tải lên slide cho đề xuất này.
          </p>
        )}
      </Card>

      {submission.status !== 'pending' ? (
        <Card>
          <h2 className="section-title">Kết quả xét duyệt</h2>
          <div className="text-sm text-muted">
            Trạng thái: <strong>{submissionStatusLabel(effective)}</strong>
            {submission.reviewed_by ? ` · Duyệt bởi ${submission.reviewed_by.name}` : ''}
            {submission.reviewed_at
              ? ` lúc ${formatEventDateTime(submission.reviewed_at)}`
              : ''}
          </div>
          {submission.review_note ? (
            <Alert
              tone={submission.status === 'rejected' ? 'destructive' : 'info'}
              className="mt-3"
            >
              {submission.review_note}
            </Alert>
          ) : null}
        </Card>
      ) : !isEventPublished ? (
        <Card>
          <h2 className="section-title">Trạng thái xét duyệt</h2>
          <div className="text-sm text-muted">
            Trạng thái hiệu lực: <strong>{submissionStatusLabel(effective)}</strong>
          </div>
          <p className="text-sm text-subtle mt-2" style={{ marginBottom: 0 }}>
            {submission.event.status === 'completed'
              ? 'Sự kiện đã kết thúc nên các thao tác phê duyệt và từ chối đề xuất đã bị vô hiệu hóa.'
              : submission.event.status === 'cancelled'
                ? 'Sự kiện đã bị hủy nên các thao tác phê duyệt và từ chối đề xuất đã bị vô hiệu hóa.'
                : 'Sự kiện hiện chưa ở trạng thái đang mở để xét duyệt đề xuất.'}
          </p>
        </Card>
      ) : (
        <div className="grid-2">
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
      )}
    </div>
  );
}

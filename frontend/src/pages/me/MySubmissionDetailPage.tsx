import { useCallback, useEffect, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { Clock, Edit3, Ticket } from 'lucide-react';
import { Badge, Card } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { Modal } from '../../components/ui/Modal';
import { LoadingState } from '../../components/ui/Feedback';
import { SubmissionForm } from '../../components/submissions/SubmissionForm';
import { SlideUploader } from '../../components/submissions/SlideUploader';
import { FallbackStatus } from '../../components/submissions/FallbackStatus';
import { apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import {
  computeEffectiveSubmissionStatus,
  formatEventDateTime,
  submissionStatusBadgeTone,
  submissionStatusLabel,
} from '../../lib/format';
import type { EventView, SpeakerSubmissionView, SubmissionPayload } from '../../types/api';

export function MySubmissionDetailPage() {
  const { submissionId } = useParams<{ submissionId: string }>();

  const [submission, setSubmission] = useState<SpeakerSubmissionView | null>(null);
  const [eventInfo, setEventInfo] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  const [editing, setEditing] = useState(false);
  const [savingEdit, setSavingEdit] = useState(false);
  const [editError, setEditError] = useState<string | null>(null);
  const [editFieldErrors, setEditFieldErrors] = useState<Record<string, string>>({});
  const [actionMsg, setActionMsg] = useState<string | null>(null);

  const [withdrawOpen, setWithdrawOpen] = useState(false);
  const [withdrawing, setWithdrawing] = useState(false);

  const loadSubmission = useCallback(async () => {
    if (!submissionId) return;
    await Promise.resolve();
    setLoading(true);
    setLoadError(null);
    try {
      const sub = await apiFetch<SpeakerSubmissionView>(
        `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}`,
      );
      setSubmission(sub);
      // Fetch event details best-effort to show speaker_materials_closes_at.
      apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(sub.event.id)}`)
        .then((ev) => setEventInfo(ev))
        .catch(() => undefined);
    } catch (err) {
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      setLoading(false);
    }
  }, [submissionId]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadSubmission();
    });
    return () => {
      active = false;
    };
  }, [loadSubmission]);

  const handleSaveEdit = async (payload: SubmissionPayload) => {
    if (!submissionId) return;
    setSavingEdit(true);
    setEditError(null);
    setEditFieldErrors({});
    setActionMsg(null);
    try {
      const updated = await apiFetch<SpeakerSubmissionView>(
        `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}`,
        {
          method: 'PATCH',
          body: payload,
        },
      );
      setSubmission(updated);
      setEditing(false);
      setActionMsg('Đã cập nhật nội dung đề xuất diễn giả.');
    } catch (err) {
      setEditFieldErrors(extractFieldErrors(err));
      setEditError(getFriendlyErrorMessage(err));
    } finally {
      setSavingEdit(false);
    }
  };

  const handleWithdraw = async () => {
    if (!submissionId) return;
    setWithdrawing(true);
    setEditError(null);
    setActionMsg(null);
    try {
      const updated = await apiFetch<SpeakerSubmissionView>(
        `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}/withdraw`,
        { method: 'POST' },
      );
      setSubmission(updated);
      setWithdrawOpen(false);
      setEditing(false);
      setActionMsg('Bạn đã rút đề xuất diễn giả này.');
    } catch (err) {
      setWithdrawOpen(false);
      setEditError(getFriendlyErrorMessage(err));
    } finally {
      setWithdrawing(false);
    }
  };

  if (loading && !submission) {
    return <LoadingState label="Đang tải chi tiết đề xuất diễn giả..." />;
  }

  if (loadError || !submission) {
    return (
      <Card>
        <Alert tone="destructive">{loadError || 'Không tìm thấy đề xuất.'}</Alert>
        <div className="mt-4">
          <Link to="/me/participations?tab=submissions" className="btn btn-primary">
            Quay lại Tham gia của tôi
          </Link>
        </div>
      </Card>
    );
  }

  const effective = computeEffectiveSubmissionStatus(
    submission.status,
    submission.event.status,
    submission.effective_status,
  );
  const isEventPublished = submission.event.status === 'published';
  const canEdit = submission.can_edit && submission.status === 'pending' && isEventPublished;
  const canWithdraw =
    (submission.status === 'pending' || submission.status === 'approved') && isEventPublished;
  const canManageFiles =
    submission.can_manage_files &&
    (submission.status === 'pending' || submission.status === 'approved') &&
    isEventPublished;
  const canViewTicket =
    Boolean(submission.participation_id) &&
    (submission.status === 'approved' ||
      (submission.status === 'withdrawn' && Boolean(submission.reviewed_at)));

  return (
    <div style={{ maxWidth: 860, margin: '0 auto' }} className="flex flex-col gap-5">
      <div className="flex items-center justify-between gap-3 flex-wrap">
        <Link
          to="/me/participations?tab=submissions"
          className="text-sm text-subtle"
          style={{ textDecoration: 'underline' }}
        >
          ← Quay lại Tham gia của tôi
        </Link>
        <Link to={`/events/${submission.event.id}`} className="btn btn-secondary btn-sm">
          Xem trang sự kiện
        </Link>
      </div>

      {actionMsg ? <Alert tone="success">{actionMsg}</Alert> : null}
      {editError && !editing ? <Alert tone="destructive">{editError}</Alert> : null}

      {effective === 'event_completed' ? (
        <Alert
          tone="info"
          title={
            submission.status === 'pending'
              ? 'Sự kiện đã kết thúc — Đề xuất không được xét duyệt'
              : 'Sự kiện đã kết thúc'
          }
        >
          {submission.status === 'pending'
            ? 'Sự kiện đã kết thúc khi đề xuất vẫn đang chờ duyệt, nên đề xuất giữ trạng thái hiệu lực "Sự kiện đã kết thúc" và không thể chỉnh sửa, rút hoặc tải lên/xóa slide mới. Tệp slide hiện có (nếu có) vẫn có thể tải xuống cho đến khi hệ thống dọn theo thời hạn lưu trữ sau khi sự kiện kết thúc.'
            : 'Sự kiện này đã kết thúc nên không thể chỉnh sửa, rút đề xuất hoặc thay đổi tệp slide. Tệp slide đã duyệt vẫn có thể tải xuống.'}
        </Alert>
      ) : effective === 'event_cancelled' ? (
        <Alert tone="warning" title="Sự kiện đã bị hủy">
          Sự kiện này đã bị hủy nên đề xuất không còn hiệu lực xét duyệt và các thao tác chỉnh sửa,
          rút đề xuất hoặc tải lên/xóa slide đã bị khóa. Tệp slide hiện có (nếu còn trong thời hạn
          lưu trữ) vẫn có thể tải xuống trước khi hệ thống tự động dọn.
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

          <div className="flex items-center gap-2 flex-wrap">
            {canViewTicket ? (
              <Link
                to={`/me/participations/${encodeURIComponent(submission.participation_id)}/ticket`}
                className="btn btn-primary btn-sm"
              >
                <Ticket size={14} aria-hidden="true" />
                Xem vé
              </Link>
            ) : null}
            {canEdit && !editing ? (
              <Button variant="outline" size="sm" onClick={() => setEditing(true)}>
                <Edit3 size={14} />
                Chỉnh sửa đề xuất
              </Button>
            ) : null}
            {canWithdraw ? (
              <Button
                variant="destructive-outline"
                size="sm"
                onClick={() => setWithdrawOpen(true)}
              >
                Rút đề xuất
              </Button>
            ) : null}
          </div>
        </div>

        {submission.review_note ? (
          <Alert
            tone={submission.status === 'rejected' ? 'destructive' : 'info'}
            title={
              submission.status === 'rejected'
                ? 'Lý do từ chối từ Ban tổ chức'
                : 'Phản hồi từ Ban tổ chức'
            }
            className="mt-4"
          >
            {submission.review_note}
            {submission.reviewed_at ? (
              <div className="text-xs text-subtle mt-1">
                Xét duyệt lúc {formatEventDateTime(submission.reviewed_at)}
              </div>
            ) : null}
          </Alert>
        ) : null}

        {!editing ? (
          <FallbackStatus fallback={submission.attendee_fallback} audience="owner" />
        ) : null}

        {canEdit && editing ? (
          <div className="mt-6">
            <SubmissionForm
              initialValues={{
                topic_title: submission.topic_title,
                topic_description: submission.topic_description ?? '',
                speaker_bio: submission.speaker_bio ?? '',
                tagsRaw: submission.tags.join(', '),
                estimated_duration_minutes:
                  submission.estimated_duration_minutes !== null
                    ? String(submission.estimated_duration_minutes)
                    : '',
                notes_to_admin: submission.notes_to_admin ?? '',
              }}
              submitLabel="Lưu chỉnh sửa"
              fallback={{
                alreadyRequested: submission.attendee_fallback?.intent_status === 'requested',
                initialReason: submission.attendee_fallback?.reason ?? '',
              }}
              submitting={savingEdit}
              formError={editError}
              fieldErrors={editFieldErrors}
              onSubmit={handleSaveEdit}
              onCancel={() => {
                setEditing(false);
                setEditError(null);
              }}
            />
          </div>
        ) : (
          <div className="flex flex-col gap-4 mt-5">
            <div>
              <div className="text-xs font-semibold text-subtle uppercase">Mô tả nội dung</div>
              <p className="mt-1" style={{ marginBottom: 0, whiteSpace: 'pre-line' }}>
                {submission.topic_description || 'Không có mô tả.'}
              </p>
            </div>

            <div>
              <div className="text-xs font-semibold text-subtle uppercase">Giới thiệu diễn giả</div>
              <p className="mt-1" style={{ marginBottom: 0, whiteSpace: 'pre-line' }}>
                {submission.speaker_bio || 'Chưa cung cấp.'}
              </p>
            </div>

            {submission.tags.length > 0 ? (
              <div>
                <div className="text-xs font-semibold text-subtle uppercase">Thẻ chủ đề</div>
                <div className="tag-list mt-2">
                  {submission.tags.map((tag) => (
                    <Badge key={tag} tone="outline">
                      #{tag}
                    </Badge>
                  ))}
                </div>
              </div>
            ) : null}

            {submission.notes_to_admin ? (
              <div>
                <div className="text-xs font-semibold text-subtle uppercase">
                  Ghi chú nội bộ cho Ban tổ chức
                </div>
                <p className="mt-1 text-muted" style={{ marginBottom: 0, whiteSpace: 'pre-line' }}>
                  {submission.notes_to_admin}
                </p>
              </div>
            ) : null}

            <div className="text-xs text-subtle tabular-nums">
              Gửi lúc {formatEventDateTime(submission.submitted_at)} · Cập nhật{' '}
              {formatEventDateTime(submission.updated_at)}
            </div>
          </div>
        )}
      </Card>

      <SlideUploader
        key={submission.id}
        submissionId={submission.id}
        activeFile={submission.file}
        canManageFiles={canManageFiles}
        eventStatus={submission.event.status}
        submissionStatus={submission.status}
        materialsClosesAt={eventInfo?.speaker_materials_closes_at}
        onChanged={loadSubmission}
      />

      <Modal
        open={withdrawOpen}
        title="Xác nhận rút đề xuất diễn giả"
        onClose={() => !withdrawing && setWithdrawOpen(false)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setWithdrawOpen(false)}
              disabled={withdrawing}
            >
              Giữ lại đề xuất
            </Button>
            <Button variant="destructive" loading={withdrawing} onClick={handleWithdraw}>
              Xác nhận rút đề xuất
            </Button>
          </>
        }
      >
        <p className="text-muted" style={{ margin: 0 }}>
          Sau khi rút đề xuất, bài nói sẽ không còn trong hàng chờ/chương trình. Bạn vẫn có thể nộp đề xuất mới hoặc đăng ký tham dự sự kiện nếu cổng vẫn đang mở.
        </p>
      </Modal>
    </div>
  );
}

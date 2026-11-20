import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { Link, useParams } from 'react-router-dom';
import {
  AlertTriangle,
  Check,
  Clock,
  Download,
  Edit3,
  FileText,
  Share2,
  Trash2,
  X,
  ExternalLink,
} from 'lucide-react';
import { Badge, Card } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { Modal } from '../../components/ui/Modal';
import { SafeMarkdown } from '../../components/ui/SafeMarkdown';
import { TextInput, TextareaField } from '../../components/ui/FormFields';
import { LoadingState } from '../../components/ui/Feedback';
import { FallbackStatus } from '../../components/submissions/FallbackStatus';
import { useAuth } from '../../context/AuthContext';
import {
  apiFetch,
  requestSpeakerSubmissionChanges,
  revokeAdminSpeakerSubmission,
} from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { countChars, toSafeHttpsHref } from '../../lib/validation';
import {
  computeEffectiveSubmissionStatus,
  DEFAULT_DISPLAY_TIME_ZONE,
  formatDateRange,
  formatEventDateTime,
  formatFileSize,
  submissionStatusBadgeTone,
  submissionStatusLabel,
  toDatetimeLocalValue,
  toIsoUtcOrNull,
} from '../../lib/format';
import { extractPresignedDownloadUrl, getAdminSubmissionFileDownloadUrl, updateAdminSubmissionSchedule } from '../../lib/submissionFilesApi';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { AdminSpeakerSubmissionView, EventView } from '../../types/api';

export function AdminSubmissionDetailPage() {
  const { submissionId } = useParams<{ submissionId: string }>();
  const { user } = useAuth();

  const [submission, setSubmission] = useState<AdminSpeakerSubmissionView | null>(null);
  const [eventInfo, setEventInfo] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());

  useDocumentTitle(
    submission ? `Duyệt diễn giả: ${submission.topic_title}` : 'Chi tiết đề xuất diễn giả',
  );

  const [approveNote, setApproveNote] = useState('');
  const [changesNote, setChangesNote] = useState('');
  const [changesNoteError, setChangesNoteError] = useState<string | null>(null);
  const [rejectNote, setRejectNote] = useState('');
  const [rejectNoteError, setRejectNoteError] = useState<string | null>(null);
  const [reviewing, setReviewing] = useState<'approve' | 'reject' | 'request_changes' | null>(
    null,
  );
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);

  const [revokeOpen, setRevokeOpen] = useState(false);
  const [revokeNote, setRevokeNote] = useState('');
  const [revokeNoteError, setRevokeNoteError] = useState<string | null>(null);
  const [revoking, setRevoking] = useState(false);

  const [downloadingSlide, setDownloadingSlide] = useState(false);
  const [downloadUrl, setDownloadUrl] = useState<string | null>(null);

  // Schedule & Slide-sharing state (API-73)
  const [sessionStartsAt, setSessionStartsAt] = useState('');
  const [sessionEndsAt, setSessionEndsAt] = useState('');
  const [sessionRoom, setSessionRoom] = useState('');
  const [displayOrderStr, setDisplayOrderStr] = useState('0');
  const scheduleEditedRef = useRef(false);
  const [scheduleFieldErrors, setScheduleFieldErrors] = useState<Record<string, string>>({});
  const [savingSchedule, setSavingSchedule] = useState(false);
  const [savingSlideApproval, setSavingSlideApproval] = useState(false);

  const syncScheduleFields = useCallback(
    (sub: AdminSpeakerSubmissionView, tz: string) => {
      setSessionStartsAt(toDatetimeLocalValue(sub.session_starts_at, tz));
      setSessionEndsAt(toDatetimeLocalValue(sub.session_ends_at, tz));
      setSessionRoom(sub.session_room ?? '');
      setDisplayOrderStr(String(sub.display_order ?? 0));
      scheduleEditedRef.current = false;
      setScheduleFieldErrors({});
    },
    [],
  );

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
      setNowMs(Date.now());
      const initialTz = sub.event.timezone || DEFAULT_DISPLAY_TIME_ZONE;
      syncScheduleFields(sub, initialTz);

      apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(sub.event.id)}`)
        .then((ev) => {
          setEventInfo(ev);
          const resolvedTz = ev.timezone || initialTz;
          if (!scheduleEditedRef.current && resolvedTz !== initialTz) {
            setSessionStartsAt(toDatetimeLocalValue(sub.session_starts_at, resolvedTz));
            setSessionEndsAt(toDatetimeLocalValue(sub.session_ends_at, resolvedTz));
          }
        })
        .catch(() => undefined);
    } catch (err) {
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      setLoading(false);
    }
  }, [submissionId, syncScheduleFields]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadDetail();
    });
    return () => {
      active = false;
    };
  }, [loadDetail]);

  const eventTimezone =
    eventInfo?.timezone || submission?.event.timezone || DEFAULT_DISPLAY_TIME_ZONE;
  const eventStartsAt = eventInfo?.starts_at || submission?.event.starts_at || null;
  const eventEndsAt = eventInfo?.ends_at || submission?.event.ends_at || null;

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
      setNowMs(Date.now());
      syncScheduleFields(updated, eventTimezone);
      setActionSuccess('Đã phê duyệt đề xuất diễn giả. Bài nói đã được đưa lên chương trình công khai.');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setReviewing(null);
    }
  };

  const handleRequestChanges = async () => {
    if (!submission) return;
    if (changesNote.includes('\0')) {
      setChangesNoteError('Nội dung yêu cầu chỉnh sửa chứa ký tự không hợp lệ.');
      return;
    }
    const note = changesNote.trim();
    const len = countChars(note);
    if (len < 1 || len > 1000) {
      setChangesNoteError('Vui lòng nhập nội dung yêu cầu chỉnh sửa (từ 1 đến 1000 ký tự).');
      return;
    }
    setChangesNoteError(null);
    setReviewing('request_changes');
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await requestSpeakerSubmissionChanges(submission.id, note);
      setSubmission(updated);
      setNowMs(Date.now());
      setChangesNote('');
      setActionSuccess('Đã gửi yêu cầu chỉnh sửa tới ứng viên diễn giả.');
    } catch (err) {
      const fields = extractFieldErrors(err);
      if (fields.review_note) {
        setChangesNoteError(fields.review_note);
      }
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setReviewing(null);
    }
  };

  const handleReject = async () => {
    if (!submission) return;
    if (rejectNote.includes('\0')) {
      setRejectNoteError('Lý do từ chối chứa ký tự không hợp lệ.');
      return;
    }
    const note = rejectNote.trim();
    const len = countChars(note);
    if (len < 1 || len > 1000) {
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
      setNowMs(Date.now());
      setActionSuccess('Đã từ chối đề xuất diễn giả và lưu phản hồi cho ứng viên.');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setReviewing(null);
    }
  };

  const handleRevokeSubmission = async (e: FormEvent) => {
    e.preventDefault();
    if (!submission) return;
    if (revokeNote.includes('\0')) {
      setRevokeNoteError('Lý do thu hồi chứa ký tự không hợp lệ.');
      return;
    }
    const note = revokeNote.trim();
    const len = countChars(note);
    if (len < 1 || len > 1000) {
      setRevokeNoteError('Vui lòng nhập lý do thu hồi bài trình bày (từ 1 đến 1000 ký tự).');
      return;
    }
    setRevokeNoteError(null);
    setRevoking(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await revokeAdminSpeakerSubmission(submission.id, note);
      setSubmission(updated);
      setNowMs(Date.now());
      setRevokeOpen(false);
      setRevokeNote('');
      setActionSuccess(
        'Đã thu hồi bài trình bày. Chủ đề đã được gỡ khỏi chương trình sự kiện và vé diễn giả không còn hiệu lực.',
      );
    } catch (err) {
      const fields = extractFieldErrors(err);
      if (fields.review_note) {
        setRevokeNoteError(fields.review_note);
      }
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setRevoking(false);
    }
  };

  const handleSaveSchedule = async (e: FormEvent) => {
    e.preventDefault();
    if (!submission) return;
    setActionError(null);
    setActionSuccess(null);

    const errs: Record<string, string> = {};
    const hasStart = sessionStartsAt.trim().length > 0;
    const hasEnd = sessionEndsAt.trim().length > 0;

    let startIso: string | null = null;
    let endIso: string | null = null;

    if (hasStart !== hasEnd) {
      const msg = 'Cần nhập đầy đủ cả giờ bắt đầu và giờ kết thúc phiên (hoặc để trống cả hai).';
      if (!hasStart) errs.session_starts_at = msg;
      if (!hasEnd) errs.session_ends_at = msg;
    } else if (hasStart && hasEnd) {
      startIso = toIsoUtcOrNull(sessionStartsAt, eventTimezone, submission.session_starts_at);
      endIso = toIsoUtcOrNull(sessionEndsAt, eventTimezone, submission.session_ends_at);
      if (!startIso) {
        errs.session_starts_at = 'Giờ bắt đầu phiên không hợp lệ trong múi giờ sự kiện.';
      }
      if (!endIso) {
        errs.session_ends_at = 'Giờ kết thúc phiên không hợp lệ trong múi giờ sự kiện.';
      }
      if (startIso && endIso) {
        if (new Date(endIso) <= new Date(startIso)) {
          errs.session_ends_at = 'Giờ kết thúc phiên phải sau giờ bắt đầu phiên.';
        } else {
          if (eventStartsAt && new Date(startIso) < new Date(eventStartsAt)) {
            errs.session_starts_at = 'Giờ bắt đầu phiên không được trước lúc sự kiện bắt đầu.';
          }
          if (eventEndsAt && new Date(endIso) > new Date(eventEndsAt)) {
            errs.session_ends_at = 'Giờ kết thúc phiên không được sau lúc sự kiện kết thúc.';
          }
        }
      }
    }

    const cleanRoom = sessionRoom.trim();
    if (cleanRoom.length > 120) {
      errs.session_room = 'Tên phòng/sân khấu tối đa 120 ký tự.';
    }

    const parsedOrder = Number(displayOrderStr.trim() === '' ? '0' : displayOrderStr.trim());
    if (!Number.isInteger(parsedOrder) || parsedOrder < 0 || parsedOrder > 10000) {
      errs.display_order = 'Thứ tự hiển thị phải là số nguyên từ 0 đến 10000.';
    }

    setScheduleFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    setSavingSchedule(true);
    try {
      const updated = await updateAdminSubmissionSchedule(submission.id, {
        session_starts_at: startIso,
        session_ends_at: endIso,
        session_room: cleanRoom || null,
        display_order: parsedOrder,
      });
      setSubmission(updated);
      syncScheduleFields(updated, eventTimezone);
      setActionSuccess('Đã lưu lịch trình phiên trình bày.');
    } catch (err) {
      setScheduleFieldErrors(extractFieldErrors(err));
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setSavingSchedule(false);
    }
  };

  const handleClearScheduleSlot = async () => {
    if (!submission) return;
    setSavingSchedule(true);
    setActionError(null);
    setActionSuccess(null);
    setScheduleFieldErrors({});
    try {
      const updated = await updateAdminSubmissionSchedule(submission.id, {
        session_starts_at: null,
        session_ends_at: null,
      });
      setSubmission(updated);
      syncScheduleFields(updated, eventTimezone);
      setActionSuccess('Đã xóa khung giờ phiên trình bày.');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setSavingSchedule(false);
    }
  };

  const handleToggleAdminSlideApproval = async (approve: boolean) => {
    if (!submission) return;
    setSavingSlideApproval(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await updateAdminSubmissionSchedule(submission.id, {
        admin_share_slides_approved: approve,
      });
      setSubmission(updated);
      setActionSuccess(
        approve
          ? 'Đã phê duyệt chia sẻ tệp slide cho người tham dự đã xác nhận.'
          : 'Đã thu hồi phê duyệt chia sẻ tệp slide.',
      );
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setSavingSlideApproval(false);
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
  const isPendingOrRevision =
    submission.status === 'pending' || submission.status === 'revision_requested';
  const eventStartMs = Date.parse(submission.event.starts_at);
  const isEventUpcoming = Number.isNaN(eventStartMs) || eventStartMs > nowMs;
  const canReview = isPendingOrRevision && isEventPublished && !isSelfSubmission;
  const canRequestChanges =
    submission.status === 'pending' && isEventPublished && !isSelfSubmission;
  const canShowRevoke =
    submission.status === 'approved' && isEventPublished && isEventUpcoming;

  const hasActiveFile = Boolean(submission.file && submission.file.status === 'active');
  const speakerOptIn = Boolean(submission.speaker_share_slides);
  const adminSlideApproved = Boolean(submission.admin_share_slides_approved);
  const canApproveSlides =
    isEventPublished && hasActiveFile && !isSelfSubmission && !savingSlideApproval;
  const canClearSlot =
    isEventPublished &&
    !savingSchedule &&
    Boolean(
      submission.session_starts_at ||
        submission.session_ends_at ||
        sessionStartsAt.trim() ||
        sessionEndsAt.trim(),
    );

  return (
    <div className="flex flex-col gap-5">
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
            {submission.applicant.headline ? (
              <div className="text-sm text-muted mt-1">{submission.applicant.headline}</div>
            ) : null}
            {submission.applicant.bio ? (
              <p className="text-sm mt-2">{submission.applicant.bio}</p>
            ) : null}
            {(() => {
              const safeGithub = toSafeHttpsHref(submission.applicant.github_url);
              const safeLinkedin = toSafeHttpsHref(submission.applicant.linkedin_url);
              const safeWebsite = toSafeHttpsHref(submission.applicant.website_url);
              const links = [
                safeGithub ? { href: safeGithub, label: 'GitHub' } : null,
                safeLinkedin ? { href: safeLinkedin, label: 'LinkedIn' } : null,
                safeWebsite ? { href: safeWebsite, label: 'Website' } : null,
              ].filter((item): item is { href: string; label: string } => item !== null);
              if (links.length === 0) return null;
              return (
                <div className="speaker-links-row mt-2">
                  {links.map((item) => (
                    <a
                      key={item.label}
                      href={item.href}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="speaker-link-pill"
                    >
                      <span>{item.label}</span>
                      <ExternalLink size={12} aria-hidden="true" />
                    </a>
                  ))}
                </div>
              );
            })()}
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

      {submission.status === 'approved' ? (
        <Card id="schedule">
          <h2 className="section-title">Lịch trình phiên &amp; Chia sẻ tài liệu</h2>
          <p className="text-sm text-subtle m-0">
            Xếp khung giờ và phòng trình bày trên chương trình sự kiện công khai.
            {eventStartsAt && eventEndsAt ? (
              <>
                {' '}
                Khung thời gian sự kiện: <strong>{formatDateRange(eventStartsAt, eventEndsAt)}</strong>{' '}
                (múi giờ nhập liệu: <strong>{eventTimezone}</strong>).
              </>
            ) : (
              <>
                {' '}
                Múi giờ nhập liệu: <strong>{eventTimezone}</strong>.
              </>
            )}
          </p>

          <form className="form-stack mt-4" onSubmit={handleSaveSchedule} noValidate>
            <div className="grid-2">
              <TextInput
                id="session-starts-at"
                type="datetime-local"
                step="any"
                label="Giờ bắt đầu phiên"
                disabled={!isEventPublished || savingSchedule}
                value={sessionStartsAt}
                onChange={(e) => {
                  setSessionStartsAt(e.target.value);
                  scheduleEditedRef.current = true;
                }}
                error={scheduleFieldErrors.session_starts_at}
              />

              <TextInput
                id="session-ends-at"
                type="datetime-local"
                step="any"
                label="Giờ kết thúc phiên"
                disabled={!isEventPublished || savingSchedule}
                value={sessionEndsAt}
                onChange={(e) => {
                  setSessionEndsAt(e.target.value);
                  scheduleEditedRef.current = true;
                }}
                error={scheduleFieldErrors.session_ends_at}
              />
            </div>

            <div className="grid-2">
              <TextInput
                id="session-room"
                label="Phòng / Sân khấu (tùy chọn)"
                maxLength={120}
                placeholder="VD: Hội trường A"
                disabled={!isEventPublished || savingSchedule}
                value={sessionRoom}
                onChange={(e) => {
                  setSessionRoom(e.target.value);
                  scheduleEditedRef.current = true;
                }}
                error={scheduleFieldErrors.session_room}
              />

              <TextInput
                id="session-display-order"
                type="number"
                min={0}
                max={10000}
                label="Thứ tự hiển thị"
                disabled={!isEventPublished || savingSchedule}
                value={displayOrderStr}
                onChange={(e) => {
                  setDisplayOrderStr(e.target.value);
                  scheduleEditedRef.current = true;
                }}
                error={scheduleFieldErrors.display_order}
                hint="Từ 0 đến 10000 (sắp xếp các phiên trùng giờ hoặc chưa xếp giờ)."
              />
            </div>

            <div className="flex items-center gap-2 flex-wrap">
              <Button
                type="submit"
                disabled={!isEventPublished || savingSchedule}
                loading={savingSchedule}
              >
                Lưu lịch phiên
              </Button>
              <Button
                type="button"
                variant="outline"
                disabled={!canClearSlot}
                onClick={handleClearScheduleSlot}
              >
                <Trash2 size={14} aria-hidden="true" />
                Xóa khung giờ
              </Button>
            </div>
          </form>

          <hr className="divider" />

          <div>
            <h3 className="section-title mb-1">Phê duyệt chia sẻ slide cho người tham dự</h3>
            <p className="text-sm text-subtle m-0">
              Cần cả diễn giả đồng ý và một Quản trị viên khác tác giả kiểm tra, phê duyệt tệp đang
              hoạt động trước khi người tham dự đã xác nhận có thể tải xuống.
            </p>

            <div className="slide-gates-grid mt-3">
              <div className="slide-gate-box">
                <span className="text-xs font-semibold text-subtle uppercase">
                  Tùy chọn của diễn giả
                </span>
                <div>
                  <Badge tone={speakerOptIn ? 'ink' : 'neutral'}>
                    {speakerOptIn
                      ? 'Diễn giả đã đồng ý chia sẻ slide'
                      : 'Diễn giả chưa bật chia sẻ slide'}
                  </Badge>
                </div>
              </div>

              <div className="slide-gate-box">
                <span className="text-xs font-semibold text-subtle uppercase">
                  Phê duyệt của Quản trị viên
                </span>
                <div>
                  <Badge tone={adminSlideApproved ? 'ink' : 'outline'}>
                    {adminSlideApproved
                      ? 'Đã phê duyệt chia sẻ tệp'
                      : 'Chưa phê duyệt chia sẻ tệp'}
                  </Badge>
                </div>
              </div>
            </div>

            {isSelfSubmission && !adminSlideApproved ? (
              <Alert tone="warning" className="mt-3">
                Bạn là tác giả của đề xuất này nên không thể tự phê duyệt chia sẻ slide. Vui lòng
                nhờ một Quản trị viên khác kiểm tra tệp và phê duyệt.
              </Alert>
            ) : !hasActiveFile && !adminSlideApproved ? (
              <p className="text-xs text-subtle mt-3 m-0">
                Cần có tệp slide đang hoạt động trên đề xuất này trước khi phê duyệt chia sẻ.
              </p>
            ) : null}

            <div className="mt-4">
              {adminSlideApproved ? (
                <Button
                  variant="destructive-outline"
                  size="sm"
                  disabled={!isEventPublished || savingSlideApproval}
                  loading={savingSlideApproval}
                  onClick={() => handleToggleAdminSlideApproval(false)}
                >
                  Thu hồi phê duyệt chia sẻ
                </Button>
              ) : (
                <Button
                  variant="outline"
                  size="sm"
                  disabled={!canApproveSlides}
                  loading={savingSlideApproval}
                  onClick={() => handleToggleAdminSlideApproval(true)}
                >
                  <Share2 size={14} aria-hidden="true" />
                  Phê duyệt chia sẻ slide
                </Button>
              )}
            </div>
          </div>
        </Card>
      ) : null}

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

      <Modal
        open={revokeOpen}
        title="Thu hồi bài trình bày"
        onClose={() => !revoking && setRevokeOpen(false)}
        footer={
          <>
            <Button
              variant="secondary"
              disabled={revoking}
              onClick={() => setRevokeOpen(false)}
            >
              Hủy
            </Button>
            <Button
              type="submit"
              form="revoke-submission-form"
              variant="destructive"
              loading={revoking}
            >
              Xác nhận thu hồi bài trình bày
            </Button>
          </>
        }
      >
        <form
          id="revoke-submission-form"
          className="form-stack"
          onSubmit={handleRevokeSubmission}
          noValidate
        >
          <Alert tone="warning">
            Sau khi thu hồi: bài trình bày sẽ rời khỏi chương trình công khai, số diễn giả đã duyệt
            của sự kiện giảm đi 1, và vé check-in của diễn giả cho bài nói này sẽ không còn hợp lệ.
          </Alert>
          <TextareaField
            id="revoke-submission-note"
            label="Lý do thu hồi bài trình bày"
            required
            autoFocus
            rows={4}
            placeholder="Nhập lý do thu hồi (từ 1 đến 1000 ký tự)..."
            disabled={revoking}
            value={revokeNote}
            onChange={(e) => {
              setRevokeNote(e.target.value);
              if (revokeNoteError) setRevokeNoteError(null);
            }}
            error={revokeNoteError ?? undefined}
            hint="Bắt buộc từ 1 đến 1000 ký tự. Diễn giả sẽ thấy lý do này trong chi tiết đề xuất của họ."
          />
        </form>
      </Modal>
    </div>
  );
}

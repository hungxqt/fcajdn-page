import { useEffect, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { Alert } from '../../components/ui/Alert';
import { LoadingState } from '../../components/ui/Feedback';
import { SubmissionForm } from '../../components/submissions/SubmissionForm';
import { useAuth } from '../../context/AuthContext';
import { apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatDateRange } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import {
  isActiveAttendeeParticipationStatus,
  type EventView,
  type SpeakerSubmissionView,
  type SubmissionPayload,
} from '../../types/api';

export function ApplyToSpeakPage() {
  const { eventId } = useParams<{ eventId: string }>();
  const navigate = useNavigate();
  const { user, refreshUser } = useAuth();

  const [event, setEvent] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  const matchedEvent =
    event && eventId && event.id.toLowerCase() === eventId.toLowerCase() ? event : null;
  useDocumentTitle(
    matchedEvent ? `Đăng ký diễn giả: ${matchedEvent.title}` : 'Đăng ký diễn giả',
  );

  const [submitting, setSubmitting] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  useEffect(() => {
    if (!eventId) return;
    let active = true;
    apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`)
      .then((ev) => {
        if (active) setEvent(ev);
      })
      .catch((err) => {
        if (active) setLoadError(getFriendlyErrorMessage(err));
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [eventId]);

  const handleSubmit = async (payload: SubmissionPayload) => {
    if (!eventId) return;
    setSubmitting(true);
    setFormError(null);
    setFieldErrors({});
    try {
      const created = await apiFetch<SpeakerSubmissionView>(
        `/api/v1/events/${encodeURIComponent(eventId)}/speaker-submissions`,
        {
          method: 'POST',
          body: payload,
        },
      );
      if (payload.save_as_default_bio) {
        await refreshUser().catch(() => undefined);
      }
      navigate(`/me/submissions/${created.id}`, { replace: true });
    } catch (err) {
      setFieldErrors(extractFieldErrors(err));
      setFormError(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  if (loading) {
    return <LoadingState label="Đang kiểm tra thông tin sự kiện..." />;
  }

  if (loadError || !event) {
    return (
      <Card>
        <Alert tone="destructive">{loadError || 'Không tìm thấy sự kiện.'}</Alert>
        <div className="mt-4">
          <Link to="/events" className="btn btn-primary">
            Quay lại Sự kiện
          </Link>
        </div>
      </Card>
    );
  }

  const participation = event.viewer?.participation ?? null;
  const activeAttendee =
    participation?.type === 'attendee' &&
    isActiveAttendeeParticipationStatus(participation.status);
  const pendingAttendee =
    participation?.type === 'attendee' && participation.status === 'pending';
  const waitlistedAttendee =
    participation?.type === 'attendee' && participation.status === 'waitlisted';
  const activeSpeaker =
    participation?.type === 'speaker' &&
    (participation.status === 'pending' || participation.status === 'approved');
  const windowClosed =
    event.status !== 'published' || !event.speaker_application_window.is_open;
  const quotaFull =
    event.max_speakers !== null && event.approved_speaker_count >= event.max_speakers;

  return (
    <div style={{ maxWidth: 760, margin: '0 auto' }} className="flex flex-col gap-5">
      <div>
        <Link
          to={`/events/${event.id}`}
          className="text-sm text-subtle"
          style={{ textDecoration: 'underline' }}
        >
          ← Quay lại chi tiết sự kiện
        </Link>
        <h1 className="page-title mt-2">Gửi đề xuất diễn giả</h1>
        <p className="page-subtitle">
          Sự kiện: <strong>{event.title}</strong> ·{' '}
          {formatDateRange(event.starts_at, event.ends_at)}
        </p>
      </div>

      {activeAttendee ? (
        <Card>
          <Alert tone="warning" title="Không thể nộp đề xuất diễn giả lúc này">
            {pendingAttendee
              ? 'Bạn đang có đơn đăng ký tham dự chờ duyệt cho sự kiện này. Mỗi người dùng chỉ tham gia với một vai trò cho mỗi sự kiện. Nếu muốn chuyển sang làm diễn giả, vui lòng rút đơn đăng ký trước.'
              : waitlistedAttendee
                ? 'Bạn đang nằm trong danh sách chờ tham dự cho sự kiện này. Mỗi người dùng chỉ tham gia với một vai trò cho mỗi sự kiện. Nếu muốn chuyển sang làm diễn giả, vui lòng rời danh sách chờ trước.'
                : 'Bạn đang giữ vé tham dự cho sự kiện này. Mỗi người dùng chỉ tham gia với một vai trò cho mỗi sự kiện. Nếu muốn chuyển sang làm diễn giả, vui lòng hủy vé tham dự trước.'}
          </Alert>
          <div className="flex gap-2 mt-4">
            <Link to={`/events/${event.id}`} className="btn btn-primary">
              {pendingAttendee
                ? 'Quay lại sự kiện để rút đơn'
                : waitlistedAttendee
                  ? 'Quay lại sự kiện để rời danh sách chờ'
                  : 'Quay lại sự kiện để hủy vé'}
            </Link>
            <Link to="/me/participations" className="btn btn-secondary">
              Tham gia của tôi
            </Link>
          </div>
        </Card>
      ) : activeSpeaker && participation?.submission_id ? (
        <Card>
          <Alert tone="info" title="Bạn đã có đề xuất cho sự kiện này">
            Bạn đã gửi đề xuất diễn giả trước đó. Bạn có thể xem chi tiết, chỉnh sửa (nếu đang chờ duyệt) hoặc tải lên slide thuyết trình tại trang đề xuất của mình.
          </Alert>
          <div className="mt-4">
            <Link
              to={`/me/submissions/${participation.submission_id}`}
              className="btn btn-primary"
            >
              Xem đề xuất của tôi
            </Link>
          </div>
        </Card>
      ) : windowClosed || quotaFull ? (
        <Card>
          <Alert tone="destructive">
            {quotaFull
              ? 'Sự kiện đã đủ số lượng diễn giả tối đa.'
              : 'Sự kiện hiện không mở nhận đề xuất diễn giả hoặc đã quá thời hạn nộp.'}
          </Alert>
          <div className="mt-4">
            <Link to={`/events/${event.id}`} className="btn btn-primary">
              Quay lại trang sự kiện
            </Link>
          </div>
        </Card>
      ) : (
        <Card>
          <SubmissionForm
            key={user?.id ?? 'anon'}
            initialValues={{ speaker_bio: user?.default_speaker_bio ?? '' }}
            showSaveAsDefaultBio
            defaultBioPrefilled={Boolean(user?.default_speaker_bio)}
            submitLabel="Gửi đề xuất diễn giả"
            fallback={{
              alreadyRequested: false,
              initialReason: '',
              registrationOpen: event.registration_window?.is_open ?? true,
            }}
            submitting={submitting}
            formError={formError}
            fieldErrors={fieldErrors}
            onSubmit={handleSubmit}
            onCancel={() => navigate(`/events/${event.id}`)}
          />
        </Card>
      )}
    </div>
  );
}

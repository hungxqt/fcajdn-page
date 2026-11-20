import { useEffect, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router-dom';
import { Alert } from '../../components/ui/Alert';
import { Button, buttonVariants } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { LoadingState } from '../../components/ui/Feedback';
import { SpeakerWizardStepper } from '../../components/events/SpeakerWizardStepper';
import { useAuth } from '../../context/AuthContext';
import { apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { cn } from '../../lib/utils';
import type { EventView, SpeakerSubmissionView, SubmissionPayload } from '../../types/api';

export function ApplyToSpeakPage() {
  const { eventId } = useParams<{ eventId: string }>();
  const navigate = useNavigate();
  const { user } = useAuth();
  const [event, setEvent] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  useEffect(() => {
    if (!eventId) return;
    let active = true;
    apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`)
      .then((loadedEvent) => { if (active) setEvent(loadedEvent); })
      .catch((error) => { if (active) setLoadError(getFriendlyErrorMessage(error)); })
      .finally(() => { if (active) setLoading(false); });
    return () => { active = false; };
  }, [eventId]);

  const handleSubmit = async (payload: SubmissionPayload): Promise<boolean> => {
    if (!eventId) return false;
    setSubmitting(true);
    setFormError(null);
    setFieldErrors({});
    try {
      const created = await apiFetch<SpeakerSubmissionView>(`/api/v1/events/${encodeURIComponent(eventId)}/speaker-submissions`, { method: 'POST', body: payload });
      navigate(`/me/submissions/${created.id}`, { replace: true });
      return true;
    } catch (error) {
      setFieldErrors(extractFieldErrors(error));
      setFormError(getFriendlyErrorMessage(error));
      return false;
    } finally {
      setSubmitting(false);
    }
  };

  if (loading) return <LoadingState label="Đang kiểm tra thông tin sự kiện..." />;
  if (loadError || !event || !user) {
    return (
      <Card className="mx-auto max-w-reading-max">
        <Alert tone="destructive">{loadError || 'Không tìm thấy sự kiện.'}</Alert>
        <Link to="/events" className={cn(buttonVariants({ variant: 'primary' }), 'mt-5')}>Quay lại Sự kiện</Link>
      </Card>
    );
  }

  const participation = event.viewer?.participation ?? null;
  const activeAttendee = participation?.type === 'attendee' && ['registered', 'pending', 'waitlisted'].includes(participation.status);
  const activeSpeaker = participation?.type === 'speaker' && ['pending', 'approved', 'revision_requested'].includes(participation.status);
  const quotaFull = event.max_speakers !== null && event.approved_speaker_count >= event.max_speakers;

  return (
    <main className="mx-auto grid w-full max-w-container-max grid-cols-4 gap-ext-16 px-ext-16 pb-ext-64 pt-7 md:grid-cols-8 md:px-7 lg:grid-cols-12 lg:px-ext-32">
      <div className="col-span-4 flex flex-col gap-6 md:col-span-6 md:col-start-2 lg:col-span-6 lg:col-start-4">
        <header>
          <Link to={`/events/${event.id}`} className="inline-flex min-h-8 items-center rounded-sm text-sm text-text-muted underline underline-offset-4 focus-visible:shadow-focus">Quay lại chi tiết sự kiện</Link>
          <h1 className="mt-4 mb-0 text-[length:var(--typography-heading-lg-font-size)] font-semibold leading-heading-lg tracking-heading-lg text-text-strong sm:text-[length:var(--typography-display-lg-font-size)] sm:leading-display-lg sm:tracking-display-lg">Gửi đề xuất diễn giả</h1>
          <p className="mt-3 mb-0 break-words text-text-muted">{event.title}</p>
        </header>

        {activeAttendee ? (
          <Card><Alert tone="warning" title="Không thể nộp đề xuất diễn giả lúc này">Bạn đang có đơn đăng ký tham dự chờ duyệt cho sự kiện này. Hãy quản lý đơn hiện tại trước khi đổi vai trò.</Alert><Link to="/me/participations" className={cn(buttonVariants({ variant: 'primary' }), 'mt-5')}>Mở tham gia của tôi</Link></Card>
        ) : activeSpeaker && participation?.submission_id ? (
          <Card><Alert tone="info" title="Bạn đã có đề xuất cho sự kiện này">Mở bài nộp hiện tại để xem trạng thái hoặc chỉnh sửa.</Alert><Link to={`/me/submissions/${participation.submission_id}`} className={cn(buttonVariants({ variant: 'primary' }), 'mt-5')}>Mở bài nộp</Link></Card>
        ) : quotaFull ? (
          <Card><Alert tone="destructive">Sự kiện đã đủ số lượng diễn giả tối đa.</Alert><Button className="mt-5" onClick={() => navigate(`/events/${event.id}`)}>Quay lại sự kiện</Button></Card>
        ) : (
          <Card className="p-6!">
            <SpeakerWizardStepper
              eventId={event.id}
              userId={user.id}
              deadline={event.speaker_application_window.closes_at}
              windowOpen={event.speaker_application_window.is_open}
              registrationOpen={event.registration_window?.is_open ?? true}
              submitting={submitting}
              formError={formError}
              fieldErrors={fieldErrors}
              onSubmit={handleSubmit}
              onCancel={() => navigate(`/events/${event.id}`)}
            />
          </Card>
        )}
      </div>
    </main>
  );
}

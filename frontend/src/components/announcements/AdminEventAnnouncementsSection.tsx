import { useCallback, useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { Bell, ExternalLink, Mail, Send } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { MarkdownEditorField } from '../ui/MarkdownEditorField';
import { Modal } from '../ui/Modal';
import { Pagination } from '../ui/Pagination';
import { SafeMarkdown } from '../ui/SafeMarkdown';
import {
  ApiError,
  createAdminEventAnnouncement,
  listAdminEventAnnouncements,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { announcementAudienceLabel, formatEventDateTime } from '../../lib/format';
import type {
  AdminAnnouncementView,
  AnnouncementAudience,
  EventView,
  PageMeta,
} from '../../types/api';

const AUDIENCE_OPTIONS: readonly {
  value: AnnouncementAudience;
  label: string;
  hint: string;
}[] = [
  {
    value: 'all_confirmed',
    label: 'Tất cả người tham dự & diễn giả đã duyệt',
    hint: 'Gửi tới toàn bộ người tham dự đã xác nhận và diễn giả đã được duyệt.',
  },
  {
    value: 'confirmed_attendees',
    label: 'Chỉ người tham dự đã xác nhận',
    hint: 'Phù hợp cho thông tin check-in, vé tham dự và hướng dẫn vào cửa.',
  },
  {
    value: 'approved_speakers',
    label: 'Chỉ diễn giả đã duyệt',
    hint: 'Phù hợp cho lịch tổng duyệt, kỹ thuật âm thanh/màn hình và tài liệu trình bày.',
  },
];

const SUBJECT_MIN = 3;
const SUBJECT_MAX = 160;
const BODY_MIN = 10;
const BODY_MAX = 10_000;

function readCooldownSeconds(err: ApiError): number {
  if (typeof err.retryAfterSeconds === 'number' && err.retryAfterSeconds > 0) {
    return Math.ceil(err.retryAfterSeconds);
  }
  const raw = err.errors?.retry_after_seconds;
  if (typeof raw === 'number' && Number.isFinite(raw) && raw > 0) {
    return Math.ceil(raw);
  }
  return 0;
}

function audienceRecipientCount(event: EventView, audience: AnnouncementAudience): number {
  switch (audience) {
    case 'all_confirmed':
      return event.registered_count + event.approved_speaker_count;
    case 'confirmed_attendees':
      return event.registered_count;
    case 'approved_speakers':
      return event.approved_speaker_count;
  }
}

function validateSubjectText(raw: string): string | undefined {
  const trimmed = raw.trim();
  const len = Array.from(trimmed).length;
  if (len < SUBJECT_MIN || len > SUBJECT_MAX) {
    return `Tiêu đề phải có từ ${SUBJECT_MIN} đến ${SUBJECT_MAX} ký tự.`;
  }
  return undefined;
}

function validateBodyText(raw: string): string | undefined {
  const trimmed = raw.trim();
  const len = Array.from(trimmed).length;
  if (len < BODY_MIN || len > BODY_MAX) {
    return `Nội dung thông báo phải có từ ${BODY_MIN} đến ${BODY_MAX.toLocaleString('vi-VN')} ký tự.`;
  }
  return undefined;
}

export function AdminEventAnnouncementsSection({ event }: { event: EventView }) {
  const subjectInputId = useId();
  const bodyInputId = useId();
  const subjectRef = useRef<HTMLInputElement | null>(null);

  const [items, setItems] = useState<AdminAnnouncementView[]>([]);
  const [meta, setMeta] = useState<PageMeta>({
    page: 1,
    page_size: 10,
    total_pages: 0,
    total_items: 0,
  });
  const [page, setPage] = useState(1);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  const [audience, setAudience] = useState<AnnouncementAudience>('all_confirmed');
  const [subject, setSubject] = useState('');
  const [bodyMarkdown, setBodyMarkdown] = useState('');
  const [sendEmail, setSendEmail] = useState(true);

  const [subjectTouched, setSubjectTouched] = useState(false);
  const [submitAttempted, setSubmitAttempted] = useState(false);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [submitSuccess, setSubmitSuccess] = useState<string | null>(null);
  const [cooldownSeconds, setCooldownSeconds] = useState(0);

  const canPublish = event.status === 'published' || event.status === 'completed';

  const loadHistory = useCallback(
    async (targetPage: number, signal?: AbortSignal) => {
      await Promise.resolve();
      if (signal?.aborted) return;
      setLoading(true);
      setLoadError(null);
      try {
        const res = await listAdminEventAnnouncements(event.id, {
          page: targetPage,
          page_size: 10,
          signal,
        });
        setItems(res.data);
        setMeta(res.meta);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        setLoadError(getFriendlyErrorMessage(err));
      } finally {
        setLoading(false);
      }
    },
    [event.id],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadHistory(page, controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadHistory, page]);

  useEffect(() => {
    if (cooldownSeconds <= 0) return;
    const timer = window.setInterval(() => {
      setCooldownSeconds((prev) => (prev <= 1 ? 0 : prev - 1));
    }, 1000);
    return () => window.clearInterval(timer);
  }, [cooldownSeconds]);

  const subjectError =
    subjectTouched || submitAttempted ? validateSubjectText(subject) : undefined;
  const bodyError = submitAttempted ? validateBodyText(bodyMarkdown) : undefined;

  const handleOpenConfirm = (e: FormEvent) => {
    e.preventDefault();
    setSubmitAttempted(true);
    setSubmitError(null);
    setSubmitSuccess(null);

    const subjErr = validateSubjectText(subject);
    if (subjErr) {
      subjectRef.current?.focus();
      return;
    }
    const mdErr = validateBodyText(bodyMarkdown);
    if (mdErr) {
      document.getElementById(bodyInputId)?.focus();
      return;
    }
    setConfirmOpen(true);
  };

  const handleConfirmSend = async () => {
    setSubmitting(true);
    setSubmitError(null);
    setSubmitSuccess(null);
    try {
      const created = await createAdminEventAnnouncement(event.id, {
        audience,
        subject: subject.trim(),
        body_markdown: bodyMarkdown.trim(),
        send_email: sendEmail,
      });
      setConfirmOpen(false);
      setSubject('');
      setBodyMarkdown('');
      setSubjectTouched(false);
      setSubmitAttempted(false);
      setSubmitSuccess(
        created.email_dispatched
          ? 'Đã phát hành thông báo sự kiện và đưa email vào hàng đợi gửi.'
          : 'Đã đăng thông báo sự kiện trong ứng dụng (không gửi email).',
      );
      if (page !== 1) {
        setPage(1);
      } else {
        await loadHistory(1);
      }
    } catch (err) {
      setConfirmOpen(false);
      if (err instanceof ApiError && err.code === 'announcement_rate_limited') {
        const secs = readCooldownSeconds(err);
        if (secs > 0) {
          setCooldownSeconds(secs);
        }
      }
      setSubmitError(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  const subjectCharCount = Array.from(subject.trim()).length;
  const selectedRecipientCount = audienceRecipientCount(event, audience);
  const announcementEmailLogsHref = `/admin/notifications?event_id=${encodeURIComponent(event.id)}&notification_type=event_announcement&status=all`;

  return (
    <div className="flex flex-col gap-5">
      <Card>
        <div className="flex items-start justify-between gap-3 flex-wrap">
          <div>
            <h2 className="section-title m-0">Thông báo tới người tham gia sự kiện</h2>
            <p className="text-sm text-muted mt-1">
              Gửi thông báo chính thức đến đúng nhóm người tham dự đã xác nhận hoặc diễn giả đã
              duyệt, đồng thời lưu lịch sử minh bạch trong trang sự kiện.
            </p>
          </div>
          <Badge tone="neutral">
            <Bell size={13} aria-hidden="true" />
            {meta.total_items} đã gửi
          </Badge>
        </div>

        {!canPublish ? (
          <div className="mt-4">
            <Alert tone="info" title="Chưa thể phát hành thông báo mới">
              {event.status === 'cancelled'
                ? 'Sự kiện đã bị hủy nên không thể phát hành thông báo mới. Lịch sử thông báo trước đó vẫn được lưu bên dưới.'
                : 'Chỉ có thể gửi thông báo sau khi sự kiện được công bố hoặc đã hoàn thành.'}
            </Alert>
          </div>
        ) : (
          <form className="form-stack mt-5" onSubmit={handleOpenConfirm} noValidate>
            {submitSuccess ? (
              <Alert tone="success" title="Phát hành thành công">
                {submitSuccess}
              </Alert>
            ) : null}

            {cooldownSeconds > 0 ? (
              <Alert tone="warning" title="Đang trong thời gian chờ giữa các lần gửi">
                Vui lòng chờ <strong className="tabular-nums">{cooldownSeconds}</strong> giây trước
                khi gửi thông báo tiếp theo cho sự kiện này.
              </Alert>
            ) : null}

            {submitError ? (
              <Alert tone="destructive" title="Không thể phát hành thông báo">
                {submitError}
              </Alert>
            ) : null}

            <Alert tone="warning" title="Lưu ý bảo mật liên kết trực tuyến">
              Không dán đường dẫn phòng họp bí mật (<code>online_url</code>) hoặc mật khẩu truy
              cập vào nội dung thông báo hay email vì email có thể bị chuyển tiếp. Người tham dự
              hợp lệ luôn xem được liên kết phòng họp trực tiếp trên trang sự kiện.
            </Alert>

            <fieldset className="announcement-fieldset">
              <legend className="field-label">
                Đối tượng nhận thông báo <span aria-hidden="true">*</span>
              </legend>
              <div className="announcement-radio-grid">
                {AUDIENCE_OPTIONS.map((opt) => {
                  const count = audienceRecipientCount(event, opt.value);
                  return (
                    <label key={opt.value} className="announcement-radio-option">
                      <input
                        type="radio"
                        name="announcement-audience"
                        value={opt.value}
                        checked={audience === opt.value}
                        onChange={() => setAudience(opt.value)}
                        disabled={submitting}
                      />
                      <div className="flex flex-col gap-1">
                        <span className="text-sm font-medium">
                          {opt.label}{' '}
                          <span className="text-xs text-subtle tabular-nums">({count} người)</span>
                        </span>
                        <span className="text-xs text-muted">{opt.hint}</span>
                      </div>
                    </label>
                  );
                })}
              </div>
            </fieldset>

            <div className="field">
              <label className="field-label" htmlFor={subjectInputId}>
                Tiêu đề thông báo <span aria-hidden="true">*</span>
              </label>
              <input
                ref={subjectRef}
                id={subjectInputId}
                name="subject"
                type="text"
                required
                minLength={SUBJECT_MIN}
                maxLength={SUBJECT_MAX}
                value={subject}
                onChange={(e) => setSubject(e.target.value)}
                onBlur={() => setSubjectTouched(true)}
                placeholder="Ví dụ: Cập nhật cổng check-in và lịch tổng duyệt"
                aria-invalid={Boolean(subjectError)}
                aria-describedby={
                  subjectError ? `${subjectInputId}-error` : `${subjectInputId}-hint`
                }
                className={`input ${subjectError ? 'input-error' : ''}`.trim()}
                disabled={submitting}
              />
              {subjectError ? (
                <span id={`${subjectInputId}-error`} className="field-error" role="alert">
                  {subjectError}
                </span>
              ) : (
                <span id={`${subjectInputId}-hint`} className="field-hint tabular-nums">
                  {subjectCharCount}/{SUBJECT_MAX} ký tự (tối thiểu {SUBJECT_MIN} ký tự)
                </span>
              )}
            </div>

            <MarkdownEditorField
              id={bodyInputId}
              label="Nội dung thông báo"
              value={bodyMarkdown}
              onChange={setBodyMarkdown}
              error={bodyError}
              required
              maxLength={BODY_MAX}
              rows={6}
              placeholder="Nhập nội dung thông báo bằng Markdown (ví dụ: lịch trình, hướng dẫn, lưu ý quan trọng)..."
              hint="Hỗ trợ Markdown an toàn (tiêu đề, danh sách, in đậm, liên kết HTTPS). Tối thiểu 10 ký tự."
            />

            <label className="checkbox-row">
              <input
                type="checkbox"
                checked={sendEmail}
                onChange={(e) => setSendEmail(e.target.checked)}
                disabled={submitting}
              />
              <span>
                Đồng thời gửi email qua hàng đợi tới các tài khoản hợp lệ thuộc nhóm người nhận đã
                chọn
              </span>
            </label>

            <div className="flex items-center justify-end gap-2">
              <Button
                type="submit"
                variant="primary"
                disabled={submitting || cooldownSeconds > 0}
              >
                <Send size={15} aria-hidden="true" />
                {cooldownSeconds > 0
                  ? `Chờ ${cooldownSeconds}s...`
                  : 'Gửi thông báo'}
              </Button>
            </div>
          </form>
        )}
      </Card>

      <Card>
        <div className="flex items-center justify-between gap-3 flex-wrap">
          <h3 className="section-title m-0">Lịch sử thông báo sự kiện</h3>
          <div className="flex items-center gap-2 flex-wrap">
            <span className="text-xs text-subtle tabular-nums">
              Tổng {meta.total_items} thông báo
            </span>
            <Link to={announcementEmailLogsHref} className="btn btn-outline btn-sm">
              <ExternalLink size={13} aria-hidden="true" />
              Nhật ký gửi email
            </Link>
          </div>
        </div>

        {loadError ? (
          <div className="mt-4">
            <Alert tone="destructive">{loadError}</Alert>
          </div>
        ) : null}

        {loading ? (
          <p className="text-sm text-muted mt-4">Đang tải lịch sử thông báo...</p>
        ) : items.length === 0 ? (
          <p className="text-sm text-muted mt-4">
            Chưa có thông báo nào được gửi cho sự kiện này.
          </p>
        ) : (
          <div className="announcement-card-list mt-4">
            {items.map((item) => (
              <article key={item.id} className="feedback-session-card">
                <div className="announcement-card-header">
                  <div className="flex flex-col gap-1">
                    <h4 className="m-0 text-base font-semibold">{item.subject}</h4>
                    <div className="announcement-meta-row">
                      <span>Người gửi: {item.author.name}</span>
                      <span aria-hidden="true">·</span>
                      <span>{formatEventDateTime(item.created_at)}</span>
                    </div>
                  </div>
                  <Badge tone="outline">{announcementAudienceLabel(item.audience)}</Badge>
                </div>

                <SafeMarkdown content={item.body_markdown} />

                <div className="announcement-delivery-row">
                  <Mail size={14} aria-hidden="true" className="text-subtle" />
                  {item.email_dispatched && item.delivery ? (
                    <>
                      <Badge tone="neutral">Tổng: {item.delivery.total}</Badge>
                      <Badge tone="ink">Đã gửi: {item.delivery.sent}</Badge>
                      <Badge tone="neutral">
                        Đang xử lý: {item.delivery.pending + item.delivery.sending}
                      </Badge>
                      {item.delivery.failed > 0 ? (
                        <Badge tone="destructive">Thất bại: {item.delivery.failed}</Badge>
                      ) : null}
                      {item.delivery.skipped > 0 ? (
                        <Badge tone="outline">Bỏ qua: {item.delivery.skipped}</Badge>
                      ) : null}
                    </>
                  ) : (
                    <span className="text-xs text-subtle">
                      Chỉ hiển thị trong ứng dụng (không phát email)
                    </span>
                  )}
                </div>
              </article>
            ))}
          </div>
        )}

        <Pagination meta={meta} onPageChange={setPage} />
      </Card>

      <Modal
        open={confirmOpen}
        title="Xác nhận phát hành thông báo"
        onClose={() => {
          if (!submitting) setConfirmOpen(false);
        }}
        footer={
          <>
            <Button
              variant="secondary"
              autoFocus
              disabled={submitting}
              onClick={() => setConfirmOpen(false)}
            >
              Quay lại
            </Button>
            <Button
              variant="primary"
              loading={submitting}
              onClick={() => void handleConfirmSend()}
            >
              Xác nhận gửi thông báo
            </Button>
          </>
        }
      >
        <div className="flex flex-col gap-3 text-sm">
          <p className="m-0">
            Thông báo sau khi phát hành sẽ hiển thị vĩnh viễn cho nhóm người nhận đã chọn và không
            thể chỉnh sửa hoặc thu hồi.
          </p>
          {selectedRecipientCount === 0 ? (
            <Alert tone="warning" title="Nhóm nhận hiện có 0 người">
              Chưa có người tham gia nào thuộc nhóm đã chọn vào lúc này. Thông báo vẫn được lưu
              lịch sử (không xếp hàng email ngay) để người được xác nhận sau này có thể xem trên
              trang sự kiện.
            </Alert>
          ) : null}
          <div className="audit-meta-box">
            <ul className="audit-meta-list">
              <li>
                <strong>Nhóm nhận:</strong> {announcementAudienceLabel(audience)} (
                <span className="tabular-nums">{selectedRecipientCount}</span> người đã xác nhận)
              </li>
              <li>
                <strong>Tiêu đề:</strong> {subject.trim()}
              </li>
              <li>
                <strong>Kênh phát hành:</strong>{' '}
                {sendEmail ? 'Hiển thị trong ứng dụng + Gửi email' : 'Chỉ hiển thị trong ứng dụng'}
              </li>
            </ul>
          </div>
        </div>
      </Modal>
    </div>
  );
}

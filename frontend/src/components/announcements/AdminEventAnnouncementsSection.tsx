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
import { useI18n } from '../../i18n/I18nContext';
import { getCurrentLocale, translate } from '../../i18n/localeStore';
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

const AUDIENCE_OPTION_VALUES: readonly AnnouncementAudience[] = [
  'all_confirmed',
  'confirmed_attendees',
  'approved_speakers',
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
    return translate(getCurrentLocale(), 'admin.announcements.errSubjectRange', {
      min: SUBJECT_MIN,
      max: SUBJECT_MAX,
    });
  }
  return undefined;
}

function validateBodyText(raw: string): string | undefined {
  const trimmed = raw.trim();
  const len = Array.from(trimmed).length;
  if (len < BODY_MIN || len > BODY_MAX) {
    const loc = getCurrentLocale();
    return translate(loc, 'admin.announcements.errBodyMarkdownRange', {
      min: BODY_MIN,
      max: BODY_MAX.toLocaleString(loc === 'en' ? 'en-US' : 'vi-VN'),
    });
  }
  return undefined;
}

export function AdminEventAnnouncementsSection({ event }: { event: EventView }) {
  const { t } = useI18n();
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
          ? t('admin.announcements.sentEmailSuccess')
          : t('admin.announcements.sentInAppSuccess'),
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
            <h2 className="section-title m-0">{t('admin.announcements.sectionTitle')}</h2>
            <p className="text-sm text-muted mt-1">{t('admin.announcements.sectionSubtitle')}</p>
          </div>
          <Badge tone="neutral">
            <Bell size={13} aria-hidden="true" />
            {t('admin.announcements.sentBadge', { count: meta.total_items })}
          </Badge>
        </div>

        {!canPublish ? (
          <div className="mt-4">
            <Alert tone="info" title={t('admin.announcements.cannotPublishTitle')}>
              {event.status === 'cancelled'
                ? t('admin.announcements.cannotPublishCancelled')
                : t('admin.announcements.cannotPublishDraft')}
            </Alert>
          </div>
        ) : (
          <form className="form-stack mt-5" onSubmit={handleOpenConfirm} noValidate>
            {submitSuccess ? (
              <Alert tone="success" title={t('admin.announcements.publishSuccessTitle')}>
                {submitSuccess}
              </Alert>
            ) : null}

            {cooldownSeconds > 0 ? (
              <Alert tone="warning" title={t('admin.announcements.cooldownTitle')}>
                {t('admin.announcements.cooldownBefore')}
                <strong className="tabular-nums">{cooldownSeconds}</strong>
                {t('admin.announcements.cooldownAfter')}
              </Alert>
            ) : null}

            {submitError ? (
              <Alert tone="destructive" title={t('admin.announcements.submitErrorTitle')}>
                {submitError}
              </Alert>
            ) : null}

            <Alert tone="warning" title={t('admin.announcements.securityTitle')}>
              {t('admin.announcements.securityBefore')}
              <code>online_url</code>
              {t('admin.announcements.securityAfter')}
            </Alert>

            <fieldset className="announcement-fieldset">
              <legend className="field-label">
                {t('admin.announcements.audienceLegend')} <span aria-hidden="true">*</span>
              </legend>
              <div className="announcement-radio-grid">
                {AUDIENCE_OPTION_VALUES.map((optValue) => {
                  const count = audienceRecipientCount(event, optValue);
                  return (
                    <label key={optValue} className="announcement-radio-option">
                      <input
                        type="radio"
                        name="announcement-audience"
                        value={optValue}
                        checked={audience === optValue}
                        onChange={() => setAudience(optValue)}
                        disabled={submitting}
                      />
                      <div className="flex flex-col gap-1">
                        <span className="text-sm font-medium">
                          {t(`admin.announcements.audiencesFull.${optValue}.label`)}{' '}
                          <span className="text-xs text-subtle tabular-nums">
                            {t('admin.announcements.audienceCountSuffix', { count })}
                          </span>
                        </span>
                        <span className="text-xs text-muted">
                          {t(`admin.announcements.audiencesFull.${optValue}.hint`)}
                        </span>
                      </div>
                    </label>
                  );
                })}
              </div>
            </fieldset>

            <div className="field">
              <label className="field-label" htmlFor={subjectInputId}>
                {t('admin.announcements.subjectLabel')} <span aria-hidden="true">*</span>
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
                placeholder={t('admin.announcements.subjectPlaceholder')}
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
                  {t('admin.announcements.subjectHintFull', {
                    count: subjectCharCount,
                    max: SUBJECT_MAX,
                    min: SUBJECT_MIN,
                  })}
                </span>
              )}
            </div>

            <MarkdownEditorField
              id={bodyInputId}
              label={t('admin.announcements.bodyMarkdownLabel')}
              value={bodyMarkdown}
              onChange={setBodyMarkdown}
              error={bodyError}
              required
              maxLength={BODY_MAX}
              rows={6}
              placeholder={t('admin.announcements.bodyMarkdownPlaceholder')}
              hint={t('admin.announcements.bodyMarkdownHintFull')}
            />

            <label className="checkbox-row">
              <input
                type="checkbox"
                checked={sendEmail}
                onChange={(e) => setSendEmail(e.target.checked)}
                disabled={submitting}
              />
              <span>{t('admin.announcements.sendEmailCheckbox')}</span>
            </label>

            <div className="flex items-center justify-end gap-2">
              <Button
                type="submit"
                variant="primary"
                disabled={submitting || cooldownSeconds > 0}
              >
                <Send size={15} aria-hidden="true" />
                {cooldownSeconds > 0
                  ? t('admin.announcements.cooldownBtn', { seconds: cooldownSeconds })
                  : t('admin.announcements.sendBtn')}
              </Button>
            </div>
          </form>
        )}
      </Card>

      <Card>
        <div className="flex items-center justify-between gap-3 flex-wrap">
          <h3 className="section-title m-0">{t('admin.announcements.historyTitle')}</h3>
          <div className="flex items-center gap-2 flex-wrap">
            <span className="text-xs text-subtle tabular-nums">
              {t('admin.announcements.historyTotal', { count: meta.total_items })}
            </span>
            <Link to={announcementEmailLogsHref} className="btn btn-outline btn-sm">
              <ExternalLink size={13} aria-hidden="true" />
              {t('admin.announcements.emailLogsLink')}
            </Link>
          </div>
        </div>

        {loadError ? (
          <div className="mt-4">
            <Alert tone="destructive">{loadError}</Alert>
          </div>
        ) : null}

        {loading ? (
          <p className="text-sm text-muted mt-4">{t('admin.announcements.historyLoading')}</p>
        ) : items.length === 0 ? (
          <p className="text-sm text-muted mt-4">{t('admin.announcements.emptyHistoryText')}</p>
        ) : (
          <div className="announcement-card-list mt-4">
            {items.map((item) => (
              <article key={item.id} className="feedback-session-card">
                <div className="announcement-card-header">
                  <div className="flex flex-col gap-1">
                    <h4 className="m-0 text-base font-semibold">{item.subject}</h4>
                    <div className="announcement-meta-row">
                      <span>
                        {t('admin.announcements.senderPrefix', { name: item.author.name })}
                      </span>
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
                      <Badge tone="neutral">
                        {t('admin.announcements.deliveryTotal', { count: item.delivery.total })}
                      </Badge>
                      <Badge tone="ink">
                        {t('admin.announcements.deliverySent', { count: item.delivery.sent })}
                      </Badge>
                      <Badge tone="neutral">
                        {t('admin.announcements.deliveryProcessing', {
                          count: item.delivery.pending + item.delivery.sending,
                        })}
                      </Badge>
                      {item.delivery.failed > 0 ? (
                        <Badge tone="destructive">
                          {t('admin.announcements.deliveryFailed', {
                            count: item.delivery.failed,
                          })}
                        </Badge>
                      ) : null}
                      {item.delivery.skipped > 0 ? (
                        <Badge tone="outline">
                          {t('admin.announcements.deliverySkipped', {
                            count: item.delivery.skipped,
                          })}
                        </Badge>
                      ) : null}
                    </>
                  ) : (
                    <span className="text-xs text-subtle">
                      {t('admin.announcements.inAppOnlyBadge')}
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
        title={t('admin.announcements.confirmModalTitle')}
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
              {t('common.back')}
            </Button>
            <Button
              variant="primary"
              loading={submitting}
              onClick={() => void handleConfirmSend()}
            >
              {t('admin.announcements.confirmModalSubmit')}
            </Button>
          </>
        }
      >
        <div className="flex flex-col gap-3 text-sm">
          <p className="m-0">{t('admin.announcements.confirmModalWarning')}</p>
          {selectedRecipientCount === 0 ? (
            <Alert tone="warning" title={t('admin.announcements.confirmZeroTitle')}>
              {t('admin.announcements.confirmZeroBody')}
            </Alert>
          ) : null}
          <div className="audit-meta-box">
            <ul className="audit-meta-list">
              <li>
                <strong>{t('admin.announcements.confirmSummaryAudience')}</strong>{' '}
                {announcementAudienceLabel(audience)} (
                <span className="tabular-nums">{selectedRecipientCount}</span>{' '}
                {t('admin.announcements.confirmSummaryCountSuffix')})
              </li>
              <li>
                <strong>{t('admin.announcements.confirmSummarySubject')}</strong> {subject.trim()}
              </li>
              <li>
                <strong>{t('admin.announcements.confirmSummaryChannel')}</strong>{' '}
                {sendEmail
                  ? t('admin.announcements.channelBoth')
                  : t('admin.announcements.channelInApp')}
              </li>
            </ul>
          </div>
        </div>
      </Modal>
    </div>
  );
}

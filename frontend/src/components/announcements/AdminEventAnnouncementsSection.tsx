import { EventPersonName } from "../../pages/admin/event-detail/EventListRow";
import { useCallback, useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { ExternalLink, Mail, Send } from 'lucide-react';
import { useEventStream } from '../../hooks/useEventStream';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { Checkbox } from '../ui/Checkbox';
import { TextInput } from '../ui/FormFields';
import { MarkdownEditorField } from '../ui/MarkdownEditorField';
import { Modal } from '../ui/Modal';
import { PaginatedList } from '../ui/PaginatedList';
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

const AUDIENCE_OPTION_META: ReadonlyArray<{
  value: AnnouncementAudience;
  label: string;
  hint: string;
}> = [
  {
    value: 'all_confirmed',
    label: 'All confirmed participants',
    hint: 'Registered attendees and approved speakers.',
  },
  {
    value: 'confirmed_attendees',
    label: 'Confirmed attendees only',
    hint: 'Only participants with registered attendee status.',
  },
  {
    value: 'approved_speakers',
    label: 'Approved speakers only',
    hint: 'Only speakers whose talks are approved.',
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
  const registeredCount = event.registered_count ?? 0;
  switch (audience) {
    case 'all_confirmed':
      return registeredCount + event.approved_speaker_count;
    case 'confirmed_attendees':
      return registeredCount;
    case 'approved_speakers':
      return event.approved_speaker_count;
  }
}

function validateSubjectText(raw: string): string | undefined {
  const trimmed = raw.trim();
  const len = Array.from(trimmed).length;
  if (len < SUBJECT_MIN || len > SUBJECT_MAX) {
    return `Subject must be between ${SUBJECT_MIN} and ${SUBJECT_MAX} characters.`;
  }
  return undefined;
}

function validateBodyText(raw: string): string | undefined {
  const trimmed = raw.trim();
  const len = Array.from(trimmed).length;
  if (len < BODY_MIN || len > BODY_MAX) {
    return `Message body must be between ${BODY_MIN} and ${BODY_MAX.toLocaleString('en-US')} characters.`;
  }
  return undefined;
}

export function AdminEventAnnouncementsSection({ event }: { event: EventView }) {
  const composerId = useId();
  const subjectInputId = useId();
  const bodyInputId = useId();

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

  const [composerOpen, setComposerOpen] = useState(false);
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
  const hasLoadedRef = useRef(false);

  const loadHistory = useCallback(
    async (targetPage: number, signal?: AbortSignal, silent = false) => {
      await Promise.resolve();
      if (signal?.aborted) return;
      const skipSpinner = silent && hasLoadedRef.current;
      if (!skipSpinner) {
        setLoading(true);
        setLoadError(null);
      }
      try {
        const res = await listAdminEventAnnouncements(event.id, {
          page: targetPage,
          page_size: 10,
          signal,
        });
        if (signal?.aborted) return;
        setItems(res.data);
        setMeta(res.meta);
        setLoadError(null);
        hasLoadedRef.current = true;
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (!skipSpinner) setLoadError(getFriendlyErrorMessage(err));
      } finally {
        if (!skipSpinner) setLoading(false);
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

  useEventStream({
    module: 'realtime.announcements',
    topics: [`event:${event.id}:announcements`],
    onEvent: () => void loadHistory(page, undefined, true),
    onResync: () => void loadHistory(page, undefined, true),
  });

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
      document.getElementById(subjectInputId)?.focus();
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
          ? 'Announcement published and notification emails queued.'
          : 'Announcement published in the event feed (in-app only).',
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
      <Card compact>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h3 className="section-title m-0">Sent announcements</h3>
          <div className="flex flex-wrap items-center gap-2">
            <Button asChild variant="outline" size="sm">
              <Link to={announcementEmailLogsHref}>
                <ExternalLink size={13} aria-hidden="true" />
                Email delivery logs
              </Link>
            </Button>
          </div>
        </div>

        <PaginatedList meta={meta} onPageChange={setPage}>
          {loadError ? (
            <div className="mt-4">
              <Alert tone="destructive">{loadError}</Alert>
            </div>
          ) : null}

          {loading ? (
            <p className="mt-4 text-sm text-text-muted">Loading announcements…</p>
          ) : items.length === 0 ? (
            <p className="mt-4 text-sm text-text-muted">
              No announcements have been sent for this event yet.
            </p>
          ) : (
            <div className="mt-2 flex flex-col gap-2">
              {items.map((item) => (
                <article
                  key={item.id}
                  className="grid min-w-0 gap-1 rounded-md border border-solid border-border-hairline bg-surface-subtle p-2.5"
                >
                  <div className="flex flex-wrap items-start justify-between gap-2">
                    <div className="min-w-0 flex-1">
                      <h4 className="m-0 truncate text-sm font-semibold text-text-strong" title={item.subject}>
                        {item.subject}
                      </h4>
                      <div className="flex flex-wrap items-center gap-2 text-xs text-text-subtle">
                        <EventPersonName id={item.author.id} name={item.author.name} />
                        <span aria-hidden="true">·</span>
                        <span>{formatEventDateTime(item.created_at)}</span>
                      </div>
                    </div>
                    <Badge tone="outline">{announcementAudienceLabel(item.audience)}</Badge>
                  </div>

                  <details>
                    <summary className="min-h-control-sm cursor-pointer py-2 text-xs font-medium text-text-muted">Message and delivery</summary>
                    <div className="max-h-64 overflow-y-auto wrap-anywhere">
                      <SafeMarkdown content={item.body_markdown} />
                    </div>

                    <div className="flex flex-wrap items-center gap-2 border-t border-x-0 border-b-0 border-solid border-border-hairline pt-2">
                      <Mail size={14} aria-hidden="true" className="text-text-subtle" />
                      {item.email_dispatched && item.delivery ? (
                        <>
                          <Badge tone="neutral">Total: {item.delivery.total}</Badge>
                          <Badge tone="ink">Sent: {item.delivery.sent}</Badge>
                          <Badge tone="neutral">
                            Pending: {item.delivery.pending + item.delivery.sending}
                          </Badge>
                          {item.delivery.failed > 0 ? (
                            <Badge tone="destructive">Failed: {item.delivery.failed}</Badge>
                          ) : null}
                          {item.delivery.skipped > 0 ? (
                            <Badge tone="outline">Skipped: {item.delivery.skipped}</Badge>
                          ) : null}
                        </>
                      ) : (
                        <span className="text-xs text-text-subtle">In-app only (no email sent)</span>
                      )}
                    </div>
                  </details>
                </article>
              ))}
            </div>
          )}
        </PaginatedList>
      </Card>

      <Card compact>
        <div className="flex flex-wrap items-start justify-between gap-3">
          <h2 className="section-title m-0">Event announcements</h2>
          {canPublish ? (
            <Button
              variant="outline"
              size="sm"
              aria-expanded={composerOpen}
              aria-controls={composerId}
              onClick={() => setComposerOpen((open) => !open)}
            >
              {composerOpen ? 'Hide composer' : 'New announcement'}
            </Button>
          ) : null}
        </div>

        {!canPublish ? (
          <div className="mt-4">
            <Alert tone="info" title="Announcements unavailable">
              {event.status === 'cancelled'
                ? 'Announcements cannot be published for a canceled event.'
                : 'Publish this event first before sending announcements.'}
            </Alert>
          </div>
        ) : composerOpen ? (
          <form id={composerId} className="form-stack mt-4" onSubmit={handleOpenConfirm} noValidate>
            {submitSuccess ? (
              <Alert tone="success" title="Announcement published">
                {submitSuccess}
              </Alert>
            ) : null}

            {cooldownSeconds > 0 ? (
              <Alert tone="warning" title="Cooldown active">
                Wait <strong className="tabular-nums">{cooldownSeconds}</strong> seconds before
                sending another announcement for this event.
              </Alert>
            ) : null}

            {submitError ? (
              <Alert tone="destructive" title="Could not publish announcement">
                {submitError}
              </Alert>
            ) : null}

            <p className="m-0 text-sm text-text-muted">
              Event links are not added automatically. Share links only with people who should have access.
            </p>

            <fieldset className="m-0 flex flex-col gap-2 border-0 p-0">
              <legend className="text-sm font-medium text-text-strong">
                Target audience <span aria-hidden="true">*</span>
              </legend>
              <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
                {AUDIENCE_OPTION_META.map((opt) => {
                  const count = audienceRecipientCount(event, opt.value);
                  return (
                    <label
                      key={opt.value}
                      className="flex cursor-pointer items-start gap-3 rounded-md border border-solid border-border-hairline bg-surface-base p-3.5 hover:border-border-strong hover:bg-surface-subtle has-[input:checked]:border-action-primary has-[input:checked]:bg-surface-subtle"
                    >
                      <input
                        type="radio"
                        name="announcement-audience"
                        value={opt.value}
                        checked={audience === opt.value}
                        onChange={() => setAudience(opt.value)}
                        disabled={submitting}
                        className="mt-1 size-4 shrink-0 accent-action-primary"
                      />
                      <div className="flex flex-col gap-1">
                        <span className="text-sm font-medium text-text-strong">
                          {opt.label}{' '}
                          <span className="text-xs text-text-subtle tabular-nums">({count})</span>
                        </span>
                        <span className="text-xs text-text-muted">{opt.hint}</span>
                      </div>
                    </label>
                  );
                })}
              </div>
            </fieldset>

            <TextInput
              id={subjectInputId}
              name="subject"
              type="text"
              label="Subject"
              required
              minLength={SUBJECT_MIN}
              maxLength={SUBJECT_MAX}
              value={subject}
              onChange={(e) => setSubject(e.target.value)}
              onBlur={() => setSubjectTouched(true)}
              placeholder="Important room or check-in update"
              error={subjectError}
              hint={`${subjectCharCount}/${SUBJECT_MAX} characters (${SUBJECT_MIN} minimum).`}
              disabled={submitting}
            />

            <MarkdownEditorField
              id={bodyInputId}
              label="Message body"
              value={bodyMarkdown}
              onChange={setBodyMarkdown}
              error={bodyError}
              required
              maxLength={BODY_MAX}
              rows={6}
              placeholder="Write the announcement using Markdown..."
              hint="Supports basic Markdown formatting (**bold**, *italic*, lists, and https:// links)."
            />

            <label className="flex cursor-pointer items-center gap-2 text-sm text-text-default">
              <Checkbox
                checked={sendEmail}
                onCheckedChange={(checked) => setSendEmail(checked === true)}
                disabled={submitting}
              />
              <span>Also send email notification to eligible recipients in this segment</span>
            </label>

            <div className="flex items-center justify-end gap-2">
              <Button
                type="submit"
                variant="primary"
                disabled={submitting || cooldownSeconds > 0}
              >
                <Send size={15} aria-hidden="true" />
                {cooldownSeconds > 0
                  ? `Wait ${cooldownSeconds}s`
                  : 'Review & send announcement'}
              </Button>
            </div>
          </form>
        ) : <div id={composerId} hidden />}
      </Card>

      <Modal
        open={confirmOpen}
        title="Confirm announcement"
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
              Back
            </Button>
            <Button
              variant="primary"
              loading={submitting}
              onClick={() => void handleConfirmSend()}
            >
              Publish announcement
            </Button>
          </>
        }
      >
        <div className="flex flex-col gap-3 text-sm">
          <p className="m-0">
            Published announcements cannot be edited or deleted once sent. Verify the audience and
            subject below:
          </p>
          {selectedRecipientCount === 0 ? (
            <Alert tone="warning" title="No current recipients">
              This segment currently has 0 recipients. It will still appear in the event feed for
              anyone eligible later.
            </Alert>
          ) : null}
          <div className="rounded-sm border border-solid border-border-hairline bg-surface-subtle p-3">
            <ul className="m-0 flex list-none flex-col gap-1.5 p-0">
              <li>
                <strong>Audience:</strong> {announcementAudienceLabel(audience)} (
                <span className="tabular-nums">{selectedRecipientCount}</span> current)
              </li>
              <li>
                <strong>Subject:</strong> {subject.trim()}
              </li>
              <li>
                <strong>Channel:</strong> {sendEmail ? 'Event feed + Email' : 'Event feed only'}
              </li>
            </ul>
          </div>
        </div>
      </Modal>
    </div>
  );
}

import { useCallback, useEffect, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { ArrowLeft, Download, FileText, Printer, RefreshCw } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge } from '../../components/ui/Card';
import { LoadingState } from '../../components/ui/Feedback';
import {
  ApiError,
  downloadSpeakerFeedbackDigestMarkdown,
  downloadSpeakerFeedbackDigestPdf,
  getMySpeakerFeedbackSummary,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatDateRange, formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { FeedbackDistribution, SpeakerOwnFeedbackSummaryView } from '../../types/api';
import '../../styles/feedback.css';
import '../../styles/print-digest.css';

const STAR_ROWS: Array<keyof FeedbackDistribution> = ['5', '4', '3', '2', '1'];

function formatInTimezoneRange(startsAt: string, endsAt: string, timezone: string): string {
  const s = new Date(startsAt);
  const e = new Date(endsAt);
  if (Number.isNaN(s.getTime()) || Number.isNaN(e.getTime())) {
    return formatDateRange(startsAt, endsAt);
  }
  try {
    const dFmt = new Intl.DateTimeFormat('en-US', {
      timeZone: timezone,
      year: 'numeric',
      month: 'short',
      day: 'numeric',
    });
    const tFmt = new Intl.DateTimeFormat('en-US', {
      timeZone: timezone,
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
    });
    const dStart = dFmt.format(s);
    const dEnd = dFmt.format(e);
    if (dStart === dEnd) {
      return `${dStart}, ${tFmt.format(s)} – ${tFmt.format(e)} (${timezone})`;
    }
    return `${dStart} ${tFmt.format(s)} – ${dEnd} ${tFmt.format(e)} (${timezone})`;
  } catch {
    return formatDateRange(startsAt, endsAt);
  }
}

export function MySpeakerFeedbackDigestPrintPage() {
  const { submissionId } = useParams<{ submissionId: string }>();
  const [digest, setDigest] = useState<SpeakerOwnFeedbackSummaryView | null>(null);
  const [loading, setLoading] = useState(true);
  const [notFound, setNotFound] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [exportError, setExportError] = useState<string | null>(null);
  const [downloadingFormat, setDownloadingFormat] = useState<'md' | 'pdf' | null>(null);

  useDocumentTitle(
    digest ? `${digest.talk_context.topic_title} — Speaker Feedback Digest` : null,
    { fallbackTitle: 'Speaker Feedback Digest' },
  );

  const loadDigest = useCallback(
    async (signal?: AbortSignal) => {
      if (!submissionId) return;
      setLoading(true);
      setNotFound(false);
      setError(null);
      try {
        const res = await getMySpeakerFeedbackSummary(submissionId, signal);
        if (signal?.aborted) return;
        setDigest(res);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (err instanceof ApiError && err.status === 404) {
          setNotFound(true);
        } else {
          setError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted) {
          setLoading(false);
        }
      }
    },
    [submissionId],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadDigest(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadDigest]);

  const handleDownload = async (format: 'md' | 'pdf') => {
    if (!submissionId || downloadingFormat) return;
    setDownloadingFormat(format);
    setExportError(null);
    try {
      if (format === 'md') {
        await downloadSpeakerFeedbackDigestMarkdown(submissionId);
      } else {
        await downloadSpeakerFeedbackDigestPdf(submissionId);
      }
    } catch (err) {
      setExportError(getFriendlyErrorMessage(err));
    } finally {
      setDownloadingFormat(null);
    }
  };

  const backHref = submissionId
    ? `/me/submissions/${encodeURIComponent(submissionId)}`
    : '/me/engagement';

  if (loading && !digest) {
    return (
      <div className="digest-print-page">
        <LoadingState label="Preparing speaker feedback digest…" />
      </div>
    );
  }

  if (notFound) {
    return (
      <div className="digest-print-page">
        <Link to="/me/engagement" className="ui-flex w-fit items-center gap-2 text-sm link-underline">
          <ArrowLeft size={14} aria-hidden="true" />
          Back to my engagement
        </Link>
        <Alert tone="warning" title="Feedback digest not found">
          You do not have access to this speaker submission or it does not exist.
        </Alert>
      </div>
    );
  }

  if (error || !digest) {
    return (
      <div className="digest-print-page">
        <Link to={backHref} className="ui-flex w-fit items-center gap-2 text-sm link-underline">
          <ArrowLeft size={14} aria-hidden="true" />
          Back
        </Link>
        <Alert tone="destructive" title="Could not load feedback digest">
          {error ?? 'Failed to load speaker feedback digest.'}
        </Alert>
        <div>
          <Button type="button" size="sm" variant="outline" onClick={() => void loadDigest()}>
            <RefreshCw size={14} aria-hidden="true" />
            Try again
          </Button>
        </div>
      </div>
    );
  }

  const ctx = digest.talk_context;
  const sess = digest.session_metrics;
  const ev = digest.event_metrics;
  const roleLabel = digest.viewer_role === 'co_speaker' ? 'Co-Speaker' : 'Primary Speaker';

  return (
    <div className="digest-print-page">
      <div className="digest-print-toolbar digest-screen-only" data-print-hidden="true">
        <Link to={backHref} className="ui-flex items-center gap-2 text-sm text-subtle link-underline">
          <ArrowLeft size={14} aria-hidden="true" />
          Back to submission feedback
        </Link>

        <div className="digest-export-actions">
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={!digest.available || downloadingFormat !== null}
            loading={downloadingFormat === 'md'}
            onClick={() => void handleDownload('md')}
          >
            <FileText size={14} aria-hidden="true" />
            Download Markdown
          </Button>
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={!digest.available || downloadingFormat !== null}
            loading={downloadingFormat === 'pdf'}
            onClick={() => void handleDownload('pdf')}
          >
            <Download size={14} aria-hidden="true" />
            Download PDF
          </Button>
          <Button
            type="button"
            size="sm"
            disabled={!digest.available}
            onClick={() => window.print()}
          >
            <Printer size={14} aria-hidden="true" />
            Print / Save as PDF
          </Button>
        </div>
      </div>

      {exportError ? (
        <div className="digest-screen-only" data-print-hidden="true">
          <Alert tone="destructive">{exportError}</Alert>
        </div>
      ) : null}

      {!digest.available ? (
        <Alert tone="info" title="Digest not available yet">
          {getFriendlyErrorMessage(
            new ApiError({
              status: 409,
              code: 'feedback_digest_unavailable',
              description: '',
            }),
          )}
        </Alert>
      ) : (
        <article className="digest-print-sheet" aria-label="Printable speaker feedback digest">
          <header>
            <div className="digest-print-brand-bar">
              <span>AWS Cloud Club Da Nang (FCAJ)</span>
              <span>Speaker Feedback Digest</span>
            </div>
            <h1 className="digest-print-title mt-4">{ctx.topic_title}</h1>
            <p className="digest-print-subtitle">
              {ctx.event_title}
              {ctx.series_title ? ` · ${ctx.series_title}` : ''}
            </p>
          </header>

          <dl className="digest-meta-grid">
            <div className="digest-meta-row">
              <dt>Event schedule</dt>
              <dd>{formatInTimezoneRange(ctx.event_starts_at, ctx.event_ends_at, ctx.event_timezone)}</dd>
            </div>
            {ctx.location_display ? (
              <div className="digest-meta-row">
                <dt>Location</dt>
                <dd>{ctx.location_display}</dd>
              </div>
            ) : null}
            {ctx.session_starts_at && ctx.session_ends_at ? (
              <div className="digest-meta-row">
                <dt>Session slot</dt>
                <dd>
                  {formatInTimezoneRange(
                    ctx.session_starts_at,
                    ctx.session_ends_at,
                    ctx.event_timezone,
                  )}
                </dd>
              </div>
            ) : null}
            {ctx.session_room ? (
              <div className="digest-meta-row">
                <dt>Room / Track</dt>
                <dd>{ctx.session_room}</dd>
              </div>
            ) : null}
            <div className="digest-meta-row">
              <dt>Your role</dt>
              <dd>{roleLabel}</dd>
            </div>
            <div className="digest-meta-row">
              <dt>Speakers</dt>
              <dd>
                {ctx.primary_speaker_name}
                {ctx.co_speaker_names.length > 0
                  ? ` (Co-speakers: ${ctx.co_speaker_names.join(', ')})`
                  : ''}
              </dd>
            </div>
          </dl>

          <div className="digest-context-split">
            <section className="digest-panel" aria-labelledby="digest-session-metrics-heading">
              <h2 id="digest-session-metrics-heading" className="digest-panel-heading">
                Your session metrics
              </h2>
              <div className="digest-table-wrap">
                <table className="digest-metrics-table">
                  <caption>Session-specific ratings and Q&amp;A activity for this talk</caption>
                  <thead>
                    <tr>
                      <th scope="col">Metric</th>
                      <th scope="col" className="digest-num">
                        Value
                      </th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <th scope="row">Average rating</th>
                      <td className="digest-num">
                        {sess.average_rating !== null ? `${sess.average_rating.toFixed(2)} / 5` : '—'}
                      </td>
                    </tr>
                    <tr>
                      <th scope="row">Session responses</th>
                      <td className="digest-num">{sess.rating_count}</td>
                    </tr>
                    <tr>
                      <th scope="row">Check-in response rate</th>
                      <td className="digest-num">
                        {sess.response_rate_of_event_check_ins_pct !== null
                          ? `${sess.response_rate_of_event_check_ins_pct.toFixed(1)}%`
                          : 'Not tracked'}
                      </td>
                    </tr>
                    <tr>
                      <th scope="row">Session Q&amp;A</th>
                      <td className="digest-num">
                        {sess.qa_questions_count} ({sess.qa_answered_count} answered)
                      </td>
                    </tr>
                  </tbody>
                </table>
              </div>
            </section>

            <section
              className="digest-panel digest-panel-event"
              aria-labelledby="digest-event-metrics-heading"
            >
              <h2 id="digest-event-metrics-heading" className="digest-panel-heading">
                Overall event context
              </h2>
              <div className="digest-table-wrap">
                <table className="digest-metrics-table">
                  <caption>
                    Event-wide attendance and overall feedback, separate from your talk metrics
                  </caption>
                  <thead>
                    <tr>
                      <th scope="col">Metric</th>
                      <th scope="col" className="digest-num">
                        Value
                      </th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <th scope="row">Confirmed attendees</th>
                      <td className="digest-num">{ev.confirmed_attendee_count}</td>
                    </tr>
                    <tr>
                      <th scope="row">Checked-in attendees</th>
                      <td className="digest-num">
                        {ev.checked_in_attendee_count !== null
                          ? ev.checked_in_attendee_count
                          : 'Not tracked'}
                      </td>
                    </tr>
                    <tr>
                      <th scope="row">Overall event rating</th>
                      <td className="digest-num">
                        {ev.overall_average_rating !== null
                          ? `${ev.overall_average_rating.toFixed(2)} / 5`
                          : '—'}{' '}
                        ({ev.overall_rating_count})
                      </td>
                    </tr>
                    <tr>
                      <th scope="row">Total event Q&amp;A</th>
                      <td className="digest-num">{ev.total_qa_questions_count}</td>
                    </tr>
                  </tbody>
                </table>
              </div>
            </section>
          </div>

          <section aria-labelledby="digest-distribution-heading">
            <h2 id="digest-distribution-heading" className="section-title mb-3">
              Session rating distribution
            </h2>
            <div className="digest-table-wrap">
              <table className="digest-metrics-table">
                <caption>Breakdown of {sess.rating_count} session rating(s) from 5 stars to 1 star</caption>
                <thead>
                  <tr>
                    <th scope="col">Rating</th>
                    <th scope="col">Share</th>
                    <th scope="col" className="digest-num">
                      Responses
                    </th>
                    <th scope="col" className="digest-num">
                      Percent
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {STAR_ROWS.map((starKey) => {
                    const count = sess.distribution?.[starKey] ?? 0;
                    const pct =
                      sess.rating_count > 0 ? ((count / sess.rating_count) * 100).toFixed(1) : '0.0';
                    return (
                      <tr key={starKey}>
                        <th scope="row">{starKey} stars</th>
                        <td>
                          <progress
                            className="feedback-progress"
                            value={count}
                            max={Math.max(sess.rating_count, 1)}
                            aria-label={`${starKey} stars: ${count} of ${sess.rating_count}`}
                          />
                        </td>
                        <td className="digest-num">{count}</td>
                        <td className="digest-num">{pct}%</td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          </section>

          <section aria-labelledby="digest-comments-heading">
            <h2 id="digest-comments-heading" className="section-title mb-3">
              Anonymized written comments
            </h2>
            {!digest.comments_visible ? (
              <div className="digest-panel digest-comment-card">
                <p className="m-0 text-sm digest-prose">
                  Written comments stay hidden until at least {digest.min_responses_threshold}{' '}
                  session responses are received ({sess.rating_count} received so far) to protect
                  attendee anonymity.
                </p>
              </div>
            ) : digest.comments.length === 0 ? (
              <p className="text-sm text-subtle m-0">
                No optional written comments were left for this session.
              </p>
            ) : (
              <div className="feedback-comment-list">
                {digest.comments.map((item, idx) => (
                  <div key={idx} className="feedback-comment-card digest-comment-card">
                    <div>
                      <Badge tone="neutral" className="tabular-nums">
                        Response {idx + 1} · {item.rating}/5 stars
                      </Badge>
                    </div>
                    <p className="feedback-comment-text digest-prose">{item.comment}</p>
                  </div>
                ))}
              </div>
            )}
          </section>

          <footer className="digest-print-footer">
            <span>
              Prepared by AWS Cloud Club Da Nang (FCAJ) · Anonymized speaker digest without
              attendee identifiers or submission timestamps.
            </span>
            <span>Generated {formatEventDateTime(digest.generated_at)}</span>
          </footer>
        </article>
      )}
    </div>
  );
}

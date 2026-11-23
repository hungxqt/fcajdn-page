import { useEffect, useRef, useState } from 'react';
import { ArrowRight, CalendarDays, Check, Copy, Download, ExternalLink } from 'lucide-react';
import { Link } from 'react-router-dom';
import { Button } from '../ui/Button';
import { StatusBadge } from '../ui/status-badge';
import { formatDateRange, formatEventDateTime } from '../../lib/format';
import { formatTicketId, ticketBlockedReasonLabel } from '../../lib/tickets';
import { eventDateKey, formatEventCardDate, formatEventTime } from '../../lib/eventFormat';
import type { TicketView } from '../../types/api';
import { QRCodePanel } from './QRCodePanel';

/** "Friday, Nov 27, 2026" in Vietnam time. */
function longDate(value: string): string {
  const date = formatEventCardDate(value);
  return [date.weekday, [date.monthDay, date.year].filter(Boolean).join(', ')].filter(Boolean).join(', ');
}

function drawWrappedText(
  context: CanvasRenderingContext2D,
  text: string,
  x: number,
  y: number,
  maxWidth: number,
  lineHeight: number,
) {
  const words = text.split(/\s+/);
  let line = '';
  let lineY = y;
  for (const word of words) {
    const candidate = line ? `${line} ${word}` : word;
    if (context.measureText(candidate).width > maxWidth && line) {
      context.fillText(line, x, lineY);
      line = word;
      lineY += lineHeight;
    } else {
      line = candidate;
    }
  }
  if (line) context.fillText(line, x, lineY);
  return lineY;
}

export function ActiveTicketHero({
  ticket,
  compact = false,
  headingLevel = 'h1',
  embedded = false,
}: {
  ticket: TicketView;
  compact?: boolean;
  headingLevel?: 'h1' | 'h2';
  /** Inside the event view the page already shows the event title and link, so the ticket omits them. */
  embedded?: boolean;
}) {
  const qrRef = useRef<SVGSVGElement>(null);
  const resetTimer = useRef<number | null>(null);
  const [copyState, setCopyState] = useState<'idle' | 'done' | 'error'>('idle');
  const [downloadState, setDownloadState] = useState<'idle' | 'loading' | 'error'>('idle');
  const ticketCode = formatTicketId(ticket.ticket_id).replaceAll('-', ' ');
  const Heading = headingLevel;
  const eligible = ticket.admission_status === 'eligible';

  useEffect(() => () => {
    if (resetTimer.current !== null) window.clearTimeout(resetTimer.current);
  }, []);

  const copyCode = async () => {
    try {
      await navigator.clipboard.writeText(ticketCode);
      setCopyState('done');
      resetTimer.current = window.setTimeout(() => setCopyState('idle'), 3000);
    } catch {
      setCopyState('error');
    }
  };

  const downloadTicket = async () => {
    if (!qrRef.current || downloadState === 'loading') return;
    setDownloadState('loading');
    try {
      await new Promise<void>((resolve) => window.setTimeout(resolve, 0));
      const canvas = document.createElement('canvas');
      canvas.width = 720;
      canvas.height = 960;
      const context = canvas.getContext('2d');
      if (!context) throw new Error('Canvas unavailable');

      const rootStyles = getComputedStyle(document.documentElement);
      context.fillStyle = rootStyles.getPropertyValue('--color-surface-base').trim();
      context.fillRect(0, 0, canvas.width, canvas.height);
      context.fillStyle = rootStyles.getPropertyValue('--color-action-primary').trim();
      context.font = '600 34px Geist, sans-serif';
      const titleBottom = drawWrappedText(context, ticket.event.title, 64, 78, 592, 44);
      context.font = '500 22px Geist, sans-serif';
      context.fillText(ticket.participant.name, 64, titleBottom + 54);
      context.font = '20px "Geist Mono", monospace';
      context.fillText(formatDateRange(ticket.event.starts_at, ticket.event.ends_at), 64, titleBottom + 94);
      const qrMarkup = new XMLSerializer().serializeToString(qrRef.current);
      const qrUrl = URL.createObjectURL(new Blob([qrMarkup], { type: 'image/svg+xml' }));
      const qrImage = new Image();
      try {
        await new Promise<void>((resolve, reject) => {
          qrImage.onload = () => resolve();
          qrImage.onerror = () => reject(new Error('QR image unavailable'));
          qrImage.src = qrUrl;
        });
        context.drawImage(qrImage, 156, titleBottom + 140, 408, 408);
      } finally {
        URL.revokeObjectURL(qrUrl);
      }
      context.font = '600 25px "Geist Mono", monospace';
      context.textAlign = 'center';
      context.fillText(ticketCode, 360, titleBottom + 604);
      context.font = '18px Geist, sans-serif';
      context.fillText('FCAJ ticket · save on your device for offline use', 360, titleBottom + 650);

      const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, 'image/png'));
      if (!blob) throw new Error('PNG unavailable');
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement('a');
      anchor.href = url;
      anchor.download = `ve-fcaj-${ticket.ticket_id}.png`;
      document.body.appendChild(anchor);
      anchor.click();
      anchor.remove();
      URL.revokeObjectURL(url);
      setDownloadState('idle');
    } catch {
      setDownloadState('error');
    }
  };

  return (
    <article className="box-border overflow-hidden rounded-md border border-solid border-border-hairline bg-surface-base shadow-card" aria-label="Event ticket">
      <div className="ui-flex-col ui-gap-6 p-6 md:p-7">
        <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-4">
          <div className="min-w-0">
            <div className="[margin-bottom:var(--spacing-3)] ui-flex ui-flex-wrap ui-items-center ui-gap-2">
              <StatusBadge
                status={eligible ? 'registered' : 'cancelled'}
                checkedInAt={ticket.checked_in_at}
              />
            </div>
            {embedded ? null : (
              <Heading className="m-0 break-words text-2xl font-semibold leading-heading tracking-heading text-text-strong md:text-5xl">
                {ticket.event.title}
              </Heading>
            )}
          </div>
          {embedded ? null : (
            <Link to={`/events/${encodeURIComponent(ticket.event.id)}`} className="ui-flex min-h-ext-48 ui-items-center ui-gap-2 rounded-lg px-4 text-sm font-medium text-text-default outline-none hover:bg-surface-muted focus-visible:shadow-focus">
              View event <ExternalLink className="size-ext-16" aria-hidden="true" />
            </Link>
          )}
        </div>

        <div className={compact ? 'grid ui-gap-6 md:grid-cols-[var(--spacing-ext-220)_minmax(0,1fr)]' : 'grid [gap:var(--spacing-7)] md:grid-cols-[var(--spacing-ext-220)_minmax(0,1fr)]'}>
          <div className="ui-flex-col ui-items-center ui-gap-3">
            {eligible ? (
              <QRCodePanel ref={qrRef} value={ticket.qr_payload} ticketId={ticket.ticket_id} />
            ) : (
              <div className="ui-flex size-ext-220 min-h-ext-220 min-w-ext-220 ui-items-center [justify-content:center] rounded-md border border-solid border-status-error-ring bg-status-error-surface p-ext-16 text-center text-sm text-status-error-text">
                {ticketBlockedReasonLabel(ticket.blocked_reason)}
              </div>
            )}
            <span className="text-center text-xs text-text-subtle">Show the QR code to the organizer</span>
            {eligible ? (
              <Button className="w-full min-h-ext-48 md:hidden" loading={downloadState === 'loading'} onClick={() => void downloadTicket()}>
                <Download className="size-ext-16" aria-hidden="true" />
                {downloadState === 'loading' ? 'Creating image…' : 'Download ticket'}
              </Button>
            ) : null}
            <div aria-live="polite" className="min-h-5 text-sm text-status-error-text md:hidden">
              {downloadState === 'error' ? 'Could not create the image. Try again.' : ''}
            </div>
          </div>

          <div className="ui-flex-col min-w-0 [gap:var(--spacing-5)]">
            <div className="event-time-range ticket-datetime" data-slot="ticket-datetime">
              <span className="ui-flex ui-items-center ui-gap-2 font-mono text-xs uppercase tracking-heading text-text-muted">
                <CalendarDays className="size-ext-16 shrink-0" aria-hidden="true" /> Date and time · GMT+7
              </span>
              <span className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 pt-2">
                <span className="text-2xl font-semibold leading-heading tracking-heading text-text-strong">
                  {longDate(ticket.event.starts_at)}
                  {eventDateKey(ticket.event.starts_at) !== eventDateKey(ticket.event.ends_at) ? <> – {longDate(ticket.event.ends_at)}</> : null}
                </span>
                <span className="ui-flex ui-items-center ui-gap-2 font-mono text-lg font-semibold tabular-nums text-text-strong">
                  <span><span className="sr-only">Starts </span>{formatEventTime(ticket.event.starts_at)}</span>
                  <ArrowRight className="size-ext-16 shrink-0 text-text-muted" aria-hidden="true" />
                  <span><span className="sr-only">Ends </span>{formatEventTime(ticket.event.ends_at)}</span>
                </span>
              </span>
            </div>
            <dl className={embedded ? "m-0 grid ui-gap-4 lg:grid-cols-3" : "m-0 grid ui-gap-4 sm:grid-cols-3"}>
              <div>
                <dt className="text-xs font-medium uppercase [letter-spacing:var(--typography-caption-letter-spacing)] text-text-subtle">Participant</dt>
                <dd className="ui-m-0 [margin-top:var(--spacing-1)] text-sm font-medium text-text-strong">{ticket.participant.name}</dd>
              </div>
              <div>
                <dt className="text-xs font-medium uppercase [letter-spacing:var(--typography-caption-letter-spacing)] text-text-subtle">Check-in</dt>
                <dd className="ui-m-0 [margin-top:var(--spacing-1)] font-mono text-sm tabular-nums text-text-strong">{ticket.checked_in_at ? `Checked in at ${formatEventDateTime(ticket.checked_in_at)}` : `Opens ${formatEventDateTime(ticket.check_in_opens_at)}`}</dd>
              </div>
              <div>
                <dt className="text-xs font-medium uppercase [letter-spacing:var(--typography-caption-letter-spacing)] text-text-subtle">Issued</dt>
                <dd className="ui-m-0 [margin-top:var(--spacing-1)] font-mono text-sm tabular-nums text-text-strong">{formatEventDateTime(ticket.issued_at)}</dd>
              </div>
            </dl>

            <div className="rounded-md bg-surface-muted p-4">
              <div className="text-xs font-medium uppercase [letter-spacing:var(--typography-caption-letter-spacing)] text-text-muted">Ticket code</div>
              <div className="ui-mt-2 ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
                <code aria-label={`Ticket code ${ticketCode}`} className="ui-flex select-all ui-flex-wrap ui-gap-2 font-mono text-base font-semibold [letter-spacing:var(--typography-caption-letter-spacing)] text-text-strong">
                  {ticketCode.split(' ').map((block) => (
                    <span key={block} className="whitespace-nowrap">{block}</span>
                  ))}
                </code>
                <Button variant="outline" size="sm" className="min-h-ext-48" onClick={() => void copyCode()}>
                  {copyState === 'done' ? <Check className="size-ext-16" aria-hidden="true" /> : <Copy className="size-ext-16" aria-hidden="true" />}
                  {copyState === 'done' ? 'Copied' : 'Copy'}
                </Button>
              </div>
              <div role="status" aria-live="polite" className="text-xs text-text-muted empty:hidden ui-mt-2">
                {copyState === 'done' ? 'Ticket code copied.' : copyState === 'error' ? 'Could not copy automatically. Select the ticket code and copy it manually.' : ''}
              </div>
            </div>

            {eligible ? (
              <div className="hidden ui-flex-wrap ui-gap-3 md:flex">
                <Button loading={downloadState === 'loading'} onClick={() => void downloadTicket()}>
                  <Download className="size-ext-16" aria-hidden="true" />
                  {downloadState === 'loading' ? 'Creating image…' : 'Download ticket'}
                </Button>
              </div>
            ) : null}
            <div aria-live="polite" className="hidden min-h-5 text-sm text-status-error-text md:block">
              {downloadState === 'error' ? 'Could not create the image. Try again.' : ''}
            </div>
          </div>
        </div>
      </div>
    </article>
  );
}

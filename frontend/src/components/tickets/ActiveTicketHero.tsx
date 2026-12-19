import { useEffect, useRef, useState } from 'react';
import { ArrowRight, CalendarDays, Check, Copy, Download, ExternalLink, MapPin, Maximize2 } from 'lucide-react';
import { QRCodeSVG } from 'qrcode.react';
import { Link } from 'react-router-dom';
import { Button } from '../ui/Button';
import { Dialog, DialogContent, DialogTitle } from '../ui/shadcn/dialog';
import { StatusBadge } from '../ui/status-badge';
import { formatDateRange, formatEventDateTime } from '../../lib/format';
import { formatTicketId, ticketBlockedReasonLabel } from '../../lib/tickets';
import { eventDateKey, formatEventCardDate, formatEventTime } from '../../lib/eventFormat';
import {
  TICKET_IMAGE_PADDING_X,
  TICKET_IMAGE_TITLE_MAX_WIDTH,
  ticketImageLayout,
  wrapTicketTitle,
} from '../../lib/ticketImage';
import { mapsSearchUrl, ticketVenue } from '../../lib/ticketVenue';
import { PAPER, QR } from '../../lib/theme/palette.generated';
import type { LocationView, TicketView } from '../../types/api';
import { QRCodePanel } from './QRCodePanel';

/** "Friday, Nov 27, 2026" in Vietnam time. */
function longDate(value: string): string {
  const date = formatEventCardDate(value);
  return [date.weekday, [date.monthDay, date.year].filter(Boolean).join(', ')].filter(Boolean).join(', ');
}

export function ActiveTicketHero({
  ticket,
  compact = false,
  headingLevel = 'h1',
  embedded = false,
  location = null,
}: {
  ticket: TicketView;
  compact?: boolean;
  headingLevel?: 'h1' | 'h2';
  /** Inside the event view the page already shows the event title and link, so the ticket omits them. */
  embedded?: boolean;
  /** Event location, when available from the event details. */
  location?: LocationView | null;
}) {
  const qrRef = useRef<SVGSVGElement>(null);
  const resetTimer = useRef<number | null>(null);
  const addressTimer = useRef<number | null>(null);
  const [copyState, setCopyState] = useState<'idle' | 'done' | 'error'>('idle');
  const [addressCopyState, setAddressCopyState] = useState<'idle' | 'done' | 'error'>('idle');
  const [downloadState, setDownloadState] = useState<'idle' | 'loading' | 'error'>('idle');
  const [qrEnlarged, setQrEnlarged] = useState(false);
  const venue = ticketVenue(location);
  const ticketCode = formatTicketId(ticket.ticket_id).replaceAll('-', ' ');
  const Heading = headingLevel;
  const eligible = ticket.admission_status === 'eligible';

  useEffect(() => () => {
    if (resetTimer.current !== null) window.clearTimeout(resetTimer.current);
    if (addressTimer.current !== null) window.clearTimeout(addressTimer.current);
  }, []);

  const copyAddress = async () => {
    if (!venue?.address) return;
    try {
      await navigator.clipboard.writeText(venue.query);
      setAddressCopyState('done');
      if (addressTimer.current !== null) window.clearTimeout(addressTimer.current);
      addressTimer.current = window.setTimeout(() => setAddressCopyState('idle'), 3000);
    } catch {
      setAddressCopyState('error');
    }
  };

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
      const context = canvas.getContext('2d');
      if (!context) throw new Error('Canvas unavailable');

      // The height follows the number of title lines, so a long title never pushes the QR or the code off the image.
      context.font = '600 34px Geist, sans-serif';
      const titleLines = wrapTicketTitle(ticket.event.title, TICKET_IMAGE_TITLE_MAX_WIDTH, (value) => context.measureText(value).width);
      const layout = ticketImageLayout(titleLines.length);
      canvas.width = layout.width;
      canvas.height = layout.height;

      // The downloaded image is a paper document: Light colors whatever theme is on screen.
      context.fillStyle = PAPER.surfaceBase;
      context.fillRect(0, 0, canvas.width, canvas.height);
      context.fillStyle = PAPER.actionPrimary;
      // Resizing the canvas resets the context state, so the title font is set again.
      context.font = '600 34px Geist, sans-serif';
      titleLines.forEach((line, index) => context.fillText(line, TICKET_IMAGE_PADDING_X, layout.titleBaselines[index]));
      context.font = '500 22px Geist, sans-serif';
      context.fillText(ticket.participant.name, TICKET_IMAGE_PADDING_X, layout.nameBaseline);
      context.font = '20px "Geist Mono", monospace';
      context.fillText(formatDateRange(ticket.event.starts_at, ticket.event.ends_at), TICKET_IMAGE_PADDING_X, layout.dateBaseline);
      const qrMarkup = new XMLSerializer().serializeToString(qrRef.current);
      const qrUrl = URL.createObjectURL(new Blob([qrMarkup], { type: 'image/svg+xml' }));
      const qrImage = new Image();
      try {
        await new Promise<void>((resolve, reject) => {
          qrImage.onload = () => resolve();
          qrImage.onerror = () => reject(new Error('QR image unavailable'));
          qrImage.src = qrUrl;
        });
        context.drawImage(qrImage, layout.qrLeft, layout.qrTop, layout.qrSize, layout.qrSize);
      } finally {
        URL.revokeObjectURL(qrUrl);
      }
      context.font = '600 25px "Geist Mono", monospace';
      context.textAlign = 'center';
      context.fillText(ticketCode, layout.width / 2, layout.codeBaseline);
      context.font = '18px Geist, sans-serif';
      context.fillText('FCAJ ticket · save on your device for offline use', layout.width / 2, layout.footerBaseline);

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
              <Button variant="outline" className="w-full min-h-ext-48" onClick={() => setQrEnlarged(true)}>
                <Maximize2 className="size-ext-16" aria-hidden="true" />
                Enlarge QR code
              </Button>
            ) : null}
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

            {!embedded && location?.type === 'online' ? (
              <div className="text-sm font-medium text-text-strong">Online</div>
            ) : null}
            {location && location.type !== 'online' ? (
              <div className="ui-flex ui-flex-col ui-gap-3" data-slot="ticket-venue">
                <div className="ui-flex ui-items-start ui-gap-2">
                  <MapPin className="mt-0.5 size-ext-16 shrink-0 text-text-muted" aria-hidden="true" />
                  <div className="min-w-0">
                    <div className="text-xs font-medium uppercase [letter-spacing:var(--typography-caption-letter-spacing)] text-text-subtle">Venue</div>
                    {venue?.name ? <div className="ui-mt-1 break-words text-sm font-medium text-text-strong">{venue.name}</div> : null}
                    <div className="ui-mt-1 break-words text-sm text-text-default">{venue?.address ?? 'Address unavailable.'}</div>
                  </div>
                </div>
                {venue?.address ? (
                  <div className="ui-flex ui-flex-col ui-gap-3">
                    <div className="ui-flex ui-flex-wrap ui-gap-3">
                      <Button asChild variant="outline" size="sm" className="min-h-ext-48">
                        <a href={mapsSearchUrl(venue.query)} target="_blank" rel="noopener noreferrer">
                          <ExternalLink className="size-ext-16" aria-hidden="true" />
                          Open in Maps
                        </a>
                      </Button>
                      <Button variant="outline" size="sm" className="min-h-ext-48" onClick={() => void copyAddress()}>
                        {addressCopyState === 'done' ? <Check className="size-ext-16" aria-hidden="true" /> : <Copy className="size-ext-16" aria-hidden="true" />}
                        {addressCopyState === 'done' ? 'Address copied' : 'Copy address'}
                      </Button>
                    </div>
                    <div role="status" aria-live="polite" className="text-xs text-text-muted empty:hidden">
                      {addressCopyState === 'done' ? 'Address copied.' : addressCopyState === 'error' ? 'Could not copy automatically. Select the address and copy it manually.' : ''}
                    </div>
                  </div>
                ) : null}
              </div>
            ) : null}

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
      {eligible ? (
        <Dialog open={qrEnlarged} onOpenChange={setQrEnlarged}>
          <DialogContent
            size="full"
            aria-describedby={undefined}
            className="theme-paper h-dvh w-full max-h-none content-center justify-items-center rounded-none border-0 bg-surface-base text-text-strong sm:p-ext-16"
          >
            <DialogTitle className="text-center text-text-strong">{ticket.participant.name}</DialogTitle>
            <QRCodeSVG
              value={ticket.qr_payload}
              level="M"
              marginSize={4}
              bgColor={QR.background}
              fgColor={QR.foreground}
              role="img"
              aria-label={`Enlarged ticket QR code ${ticket.ticket_id}`}
              className="block aspect-square h-auto w-full max-w-[min(92vw,72dvh)]"
            />
            <code className="text-center font-mono text-lg font-semibold [letter-spacing:var(--typography-caption-letter-spacing)] text-text-strong">{ticketCode}</code>
          </DialogContent>
        </Dialog>
      ) : null}
    </article>
  );
}

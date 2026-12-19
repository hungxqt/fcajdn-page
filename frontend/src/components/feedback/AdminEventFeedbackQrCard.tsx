import { useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { eventQrLink } from '../../lib/eventQr';
import { EventQrCode } from '../events/EventQrCode';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';

export function AdminEventFeedbackQrCard({ eventId }: { eventId: string }) {
  const qrRef = useRef<SVGSVGElement>(null);
  const [copyStatus, setCopyStatus] = useState<'copied' | 'error' | null>(null);
  const link = eventQrLink(eventId, 'feedback');

  async function copyLink() {
    try {
      await navigator.clipboard.writeText(link.url);
      setCopyStatus('copied');
    } catch {
      setCopyStatus('error');
    }
  }

  function downloadQr() {
    const svg = qrRef.current?.cloneNode(true) as SVGSVGElement | undefined;
    if (!svg) return;
    svg.removeAttribute('class');
    svg.setAttribute('width', '1024');
    svg.setAttribute('height', '1024');
    // XMLSerializer adds the SVG namespace, so the download renders on its own.
    const markup = new XMLSerializer().serializeToString(svg);
    const download = document.createElement('a');
    download.href = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(markup)}`;
    download.download = `event-${encodeURIComponent(eventId)}-feedback-qr.svg`;
    download.click();
  }

  return (
    <Card>
      <h2 className="ui-m-0 ui-mb-4 text-lg font-semibold text-text-strong">Feedback QR</h2>
      <div className="ui-flex ui-flex-col ui-items-start ui-gap-6 sm:flex-row sm:items-center">
        <div className="theme-paper w-full max-w-fit self-center overflow-hidden rounded-md border border-solid border-border-hairline bg-surface-base">
          <EventQrCode ref={qrRef} link={link} size={176} />
        </div>
        <div className="min-w-0 ui-flex ui-flex-col ui-gap-3">
          <Link
            to={link.path}
            className="w-fit max-w-full rounded-sm font-mono text-sm break-all text-text-strong underline underline-offset-4 hover:text-text-muted focus-visible:shadow-focus focus-visible:outline-hidden"
          >
            {link.url}
          </Link>
          <div className="ui-flex ui-flex-wrap ui-gap-2">
            <Button type="button" variant="outline" className="ui-touch-target" onClick={() => void copyLink()}>
              Copy link
            </Button>
            <Button type="button" variant="outline" className="ui-touch-target" onClick={downloadQr}>
              Download SVG
            </Button>
            <Button asChild className="ui-touch-target">
              <Link to={`/admin/events/${encodeURIComponent(eventId)}/feedback/present`}>Open presenter</Link>
            </Button>
          </div>
          <div role="status" className={copyStatus === 'error' ? 'text-sm text-status-error-text' : 'text-sm text-text-muted'}>
            {copyStatus === 'copied' ? 'Feedback link copied.' : null}
            {copyStatus === 'error' ? 'Could not copy the link. Select and copy it manually.' : null}
          </div>
        </div>
      </div>
    </Card>
  );
}

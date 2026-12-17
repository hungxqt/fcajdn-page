import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { ArrowLeft, Award, Check, Copy, ExternalLink, Printer, RefreshCw, Share2 } from 'lucide-react';
import { QRCodeSVG } from 'qrcode.react';
import { AccountFrame } from '../../components/me/AccountFrame';
import { ShareCardDialog } from '../../components/share/ShareCardDialog';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { LoadingState } from '../../components/ui/Feedback';
import { ApiError, issueMyCertificate } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatReadableDateRange, formatReadableDateTime } from '../../lib/eventFormat';
import type { ShareCardPayload } from '../../lib/shareCards';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { CertificateOwnerView } from '../../types/api';

function roleTitle(roleKind: CertificateOwnerView['role_kind']): string {
  return roleKind === 'speaker' ? 'Certificate of Speaking' : 'Certificate of Attendance';
}

export function MyCertificatePage() {
  const { participationId } = useParams<{ participationId: string }>();

  const [certificate, setCertificate] = useState<CertificateOwnerView | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [notFound, setNotFound] = useState(false);
  const [copied, setCopied] = useState(false);
  const [shareOpen, setShareOpen] = useState(false);
  const copyTimerRef = useRef<number | null>(null);

  const [qrStyle] = useState(() => {
    const styles = getComputedStyle(document.documentElement);
    return {
      background: styles.getPropertyValue('--color-surface-base').trim() || '#ffffff',
      foreground: styles.getPropertyValue('--color-surface-inverse').trim() || '#000000',
    };
  });

  useDocumentTitle(
    certificate ? `${roleTitle(certificate.role_kind)} — ${certificate.event_title}` : null,
    { fallbackTitle: 'Event certificate' },
  );

  const loadCertificate = useCallback(async () => {
    if (!participationId) return;
    setLoading(true);
    setError(null);
    setNotFound(false);
    try {
      const cert = await issueMyCertificate(participationId);
      setCertificate(cert);
    } catch (err) {
      if (err instanceof ApiError && err.status === 404) {
        setNotFound(true);
      } else {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      setLoading(false);
    }
  }, [participationId]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadCertificate();
    });
    return () => {
      active = false;
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, [loadCertificate]);

  const verifyPath = certificate
    ? `/certificates/${encodeURIComponent(certificate.certificate_code)}`
    : '';
  const verifyUrl =
    certificate && typeof window !== 'undefined'
      ? `${window.location.origin}${verifyPath}`
      : verifyPath;

  const handleCopyVerifyLink = async () => {
    if (!verifyUrl) return;
    try {
      await navigator.clipboard.writeText(verifyUrl);
      setCopied(true);
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
      copyTimerRef.current = window.setTimeout(() => setCopied(false), 2500);
    } catch {
      setCopied(false);
    }
  };

  if (loading) {
    return (
      <AccountFrame>
        <LoadingState label="Preparing certificate…" />
      </AccountFrame>
    );
  }

  if (notFound) {
    return (
      <AccountFrame>
        <div className="ui-flex ui-flex-col ui-gap-4">
          <Link to="/me" className="ui-flex w-fit items-center gap-2 text-sm text-text-subtle underline underline-offset-4">
            <ArrowLeft size={14} aria-hidden="true" />
            Back to My events
          </Link>
          <Alert tone="warning" title="Certificate unavailable">
            This participation record was not found on your account.
          </Alert>
        </div>
      </AccountFrame>
    );
  }

  if (error || !certificate) {
    return (
      <AccountFrame>
        <div className="ui-flex ui-flex-col ui-gap-4">
          <Link to="/me" className="ui-flex w-fit items-center gap-2 text-sm text-text-subtle underline underline-offset-4">
            <ArrowLeft size={14} aria-hidden="true" />
            Back to My events
          </Link>
          <Alert tone="destructive" title="Could not issue certificate">
            {error ?? 'Certificate could not be issued for this participation.'}
          </Alert>
          <div>
            <Button variant="outline" size="sm" onClick={() => void loadCertificate()}>
              <RefreshCw size={14} aria-hidden="true" />
              Try again
            </Button>
          </div>
        </div>
      </AccountFrame>
    );
  }

  const heading = roleTitle(certificate.role_kind);
  const sharePayload: ShareCardPayload =
    certificate.role_kind === 'speaker'
      ? {
          type: 'speaker_certificate',
          certificateCode: certificate.certificate_code,
          recipientName: certificate.recipient_name,
          eventId: certificate.event_id,
          eventTitle: certificate.event_title,
          topicTitle: certificate.topic_title,
          eventStartsAt: certificate.event_starts_at,
          eventEndsAt: certificate.event_ends_at,
          verifyUrl,
        }
      : {
          type: 'attendance_certificate',
          certificateCode: certificate.certificate_code,
          recipientName: certificate.recipient_name,
          eventId: certificate.event_id,
          eventTitle: certificate.event_title,
          eventStartsAt: certificate.event_starts_at,
          eventEndsAt: certificate.event_ends_at,
          verifyUrl,
        };

  return (
    <AccountFrame>
      <div className="ui-flex ui-flex-col ui-gap-5">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
          <Link
            to={`/me/events/${encodeURIComponent(certificate.event_id)}`}
            className="ui-flex items-center gap-2 text-sm text-text-subtle underline underline-offset-4 hover:text-text-strong"
          >
            <ArrowLeft size={14} aria-hidden="true" />
            Back to event participation
          </Link>

          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => setShareOpen(true)}
            >
              <Share2 size={14} aria-hidden="true" />
              Create share card
            </Button>
            <Button variant="outline" size="sm" onClick={() => void handleCopyVerifyLink()}>
              {copied ? <Check size={14} aria-hidden="true" /> : <Copy size={14} aria-hidden="true" />}
              {copied ? 'Verification link copied' : 'Copy verification link'}
            </Button>
            <Button asChild variant="secondary" size="sm">
              <Link to={verifyPath}>
                <ExternalLink size={14} aria-hidden="true" />
                Public verification page
              </Link>
            </Button>
            <Button size="sm" onClick={() => window.print()}>
              <Printer size={14} aria-hidden="true" />
              Print / Save PDF
            </Button>
          </div>
        </div>

        <Card className="certificate-print-sheet border-border-strong p-6 sm:p-8" data-slot="certificate-sheet">
          <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-6">
            <div className="min-w-0 flex-1">
              <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                <Badge tone="ink">
                  <Award size={12} aria-hidden="true" />
                  Verified Credential
                </Badge>
                <Badge tone="outline">
                  {certificate.role_kind === 'speaker' ? 'Speaker' : 'Confirmed attendee'}
                </Badge>
              </div>

              <h1 className="ui-m-0 ui-mt-4 text-2xl font-semibold tracking-heading text-text-strong sm:text-4xl">
                {heading}
              </h1>
              <p className="ui-m-0 ui-mt-2 text-sm text-text-subtle">
                Awarded to
              </p>
              <p className="ui-m-0 ui-mt-1 text-xl font-semibold text-text-strong sm:text-2xl">
                {certificate.recipient_name}
              </p>

              <p className="ui-m-0 ui-mt-4 text-sm text-text-muted">
                {certificate.role_kind === 'speaker'
                  ? 'For presenting an approved session at'
                  : 'For confirmed attendance at'}{' '}
                <strong className="text-text-strong">{certificate.event_title}</strong>
              </p>

              {certificate.topic_title ? (
                <div className="ui-mt-4 rounded-md border border-solid border-border-hairline bg-surface-subtle p-3">
                  <div className="text-xs font-medium uppercase tracking-wide text-text-subtle">
                    Talk topic
                  </div>
                  <div className="ui-mt-1 text-base font-medium text-text-strong">
                    {certificate.topic_title}
                  </div>
                </div>
              ) : null}

              <dl className="ui-mt-6 grid grid-cols-1 gap-4 border-x-0 border-b-0 border-t border-solid border-border-hairline pt-4 sm:grid-cols-2">
                <div>
                  <dt className="text-xs font-medium uppercase tracking-wide text-text-subtle">
                    Event schedule
                  </dt>
                  <dd className="ui-m-0 ui-mt-1 text-sm text-text-default tabular-nums">
                    {formatReadableDateRange(certificate.event_starts_at, certificate.event_ends_at)}
                    <div className="text-xs text-text-subtle">{certificate.event_timezone}</div>
                  </dd>
                </div>
                <div>
                  <dt className="text-xs font-medium uppercase tracking-wide text-text-subtle">
                    Certificate code
                  </dt>
                  <dd className="ui-m-0 ui-mt-1 font-mono text-sm font-semibold text-text-strong tabular-nums">
                    {certificate.certificate_code}
                  </dd>
                  <div className="text-xs text-text-subtle">
                    Issued {formatReadableDateTime(certificate.issued_at)}
                  </div>
                </div>
              </dl>
            </div>

            <div className="ui-flex ui-flex-col ui-items-center ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-base p-4">
              <QRCodeSVG
                value={verifyUrl}
                level="M"
                marginSize={2}
                bgColor={qrStyle.background}
                fgColor={qrStyle.foreground}
                role="img"
                aria-label={`Certificate verification QR code ${certificate.certificate_code}`}
                className="block size-ext-140"
              />
              <span className="text-xs text-text-subtle">Scan to verify</span>
              <span
                className="max-w-ext-188 break-all text-center font-mono text-xs text-text-muted"
                data-slot="certificate-verify-url"
              >
                {verifyUrl.replace(/^https?:\/\//, '')}
              </span>
            </div>
          </div>
        </Card>
      </div>
      <ShareCardDialog
        open={shareOpen}
        onClose={() => setShareOpen(false)}
        payload={sharePayload}
      />
    </AccountFrame>
  );
}

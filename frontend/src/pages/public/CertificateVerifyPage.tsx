import { useEffect, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { ArrowLeft, Award, Calendar, CheckCircle2, ExternalLink } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { ApiError, verifyPublicCertificate } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatDateRange, formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { CertificatePublicView } from '../../types/api';

export function CertificateVerifyPage() {
  const { certificateCode } = useParams<{ certificateCode: string }>();

  const [certificate, setCertificate] = useState<CertificatePublicView | null>(null);
  const [loading, setLoading] = useState(true);
  const [notFound, setNotFound] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useDocumentTitle(
    certificate ? `Verified Certificate ${certificate.certificate_code}` : 'Certificate verification',
    { fallbackTitle: 'Certificate verification' },
  );

  useEffect(() => {
    if (!certificateCode) return;
    const controller = new AbortController();
    let active = true;

    Promise.resolve().then(async () => {
      if (!active) return;
      setLoading(true);
      setNotFound(false);
      setError(null);
      try {
        const res = await verifyPublicCertificate(certificateCode, controller.signal);
        if (!active) return;
        setCertificate(res);
      } catch (err) {
        if (!active || (err instanceof DOMException && err.name === 'AbortError')) return;
        if (err instanceof ApiError && err.status === 404) {
          setNotFound(true);
        } else {
          setError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (active) setLoading(false);
      }
    });

    return () => {
      active = false;
      controller.abort();
    };
  }, [certificateCode]);

  if (loading) {
    return (
      <div className="mx-auto w-full max-w-(--layout-reading-max) py-6">
        <LoadingState label="Verifying certificate…" />
      </div>
    );
  }

  if (notFound) {
    return (
      <div className="mx-auto flex w-full max-w-(--layout-reading-max) flex-col gap-4 py-6">
        <EmptyState
          title="Certificate not found"
          description="No valid event certificate matches this verification code."
          action={
            <Button asChild variant="outline">
              <Link to="/events">Browse events</Link>
            </Button>
          }
        />
      </div>
    );
  }

  if (error || !certificate) {
    return (
      <div className="mx-auto flex w-full max-w-(--layout-reading-max) flex-col gap-4 py-6">
        <Alert tone="destructive">{error ?? 'Could not verify this certificate.'}</Alert>
        <div>
          <Button asChild variant="outline" size="sm">
            <Link to="/events">Back to events</Link>
          </Button>
        </div>
      </div>
    );
  }

  return (
    <div className="mx-auto flex w-full max-w-(--layout-reading-max) flex-col gap-5 py-6">
      <Link
        to={`/events/${encodeURIComponent(certificate.event_id)}`}
        className="ui-flex w-fit items-center gap-2 text-sm text-text-subtle underline underline-offset-4 hover:text-text-strong"
      >
        <ArrowLeft size={14} aria-hidden="true" />
        View event
      </Link>

      <Card className="p-6 sm:p-8" data-slot="certificate-verification-card">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          <Badge tone="ink">
            <CheckCircle2 size={12} aria-hidden="true" />
            Verified certificate
          </Badge>
          <Badge tone="outline">
            <Award size={12} aria-hidden="true" />
            {certificate.role_kind === 'speaker' ? 'Speaker' : 'Attendee'}
          </Badge>
        </div>

        <h1 className="ui-m-0 ui-mt-4 text-2xl font-semibold tracking-heading text-text-strong sm:text-3xl">
          {certificate.role_kind === 'speaker' ? 'Certificate of Speaking' : 'Certificate of Attendance'}
        </h1>

        <dl className="ui-mt-6 grid grid-cols-1 gap-4 border-x-0 border-b-0 border-t border-solid border-border-hairline pt-5 sm:grid-cols-2">
          <div>
            <dt className="text-xs font-medium uppercase tracking-wide text-text-subtle">Recipient</dt>
            <dd className="ui-m-0 ui-mt-1 text-base font-semibold text-text-strong">
              {certificate.recipient_name}
            </dd>
          </div>
          <div>
            <dt className="text-xs font-medium uppercase tracking-wide text-text-subtle">
              Certificate code
            </dt>
            <dd className="ui-m-0 ui-mt-1 font-mono text-sm font-semibold text-text-strong tabular-nums">
              {certificate.certificate_code}
            </dd>
          </div>
          <div>
            <dt className="text-xs font-medium uppercase tracking-wide text-text-subtle">Event</dt>
            <dd className="ui-m-0 ui-mt-1 text-sm font-medium text-text-strong">
              <Link
                to={`/events/${encodeURIComponent(certificate.event_id)}`}
                className="inline-flex items-center gap-1 text-text-strong underline underline-offset-4"
              >
                {certificate.event_title}
                <ExternalLink size={12} aria-hidden="true" />
              </Link>
            </dd>
          </div>
          <div>
            <dt className="text-xs font-medium uppercase tracking-wide text-text-subtle">
              Event schedule
            </dt>
            <dd className="ui-m-0 ui-mt-1 text-sm text-text-default tabular-nums">
              <span className="inline-flex items-center gap-1.5">
                <Calendar size={13} aria-hidden="true" />
                {formatDateRange(certificate.event_starts_at, certificate.event_ends_at)}
              </span>
              <div className="text-xs text-text-subtle">{certificate.event_timezone}</div>
            </dd>
          </div>
          {certificate.topic_title ? (
            <div className="sm:col-span-2">
              <dt className="text-xs font-medium uppercase tracking-wide text-text-subtle">
                Talk topic
              </dt>
              <dd className="ui-m-0 ui-mt-1 text-sm font-medium text-text-strong">
                {certificate.topic_title}
              </dd>
            </div>
          ) : null}
          <div>
            <dt className="text-xs font-medium uppercase tracking-wide text-text-subtle">Issued</dt>
            <dd className="ui-m-0 ui-mt-1 text-sm text-text-subtle tabular-nums">
              {formatEventDateTime(certificate.issued_at)}
            </dd>
          </div>
        </dl>
      </Card>
    </div>
  );
}

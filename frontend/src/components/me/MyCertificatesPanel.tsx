import { Award, ExternalLink, RefreshCw, Share2 } from 'lucide-react';
import { Link } from 'react-router-dom';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import { formatDateRange, formatEventDateTime } from '../../lib/format';
import type { CertificateOwnerView, PageMeta } from '../../types/api';

export type CertificateRoleFilter = 'all' | 'attendee' | 'speaker';

export interface MyCertificatesPanelProps {
  certificates: CertificateOwnerView[];
  meta: PageMeta | null;
  loading: boolean;
  error: string | null;
  roleFilter: CertificateRoleFilter;
  onRoleFilterChange: (role: CertificateRoleFilter) => void;
  onPageChange: (page: number) => void;
  onShare: (cert: CertificateOwnerView) => void;
  onRetry: () => void;
}

const FILTER_OPTIONS: Array<{ value: CertificateRoleFilter; label: string }> = [
  { value: 'all', label: 'All roles' },
  { value: 'attendee', label: 'Attendee' },
  { value: 'speaker', label: 'Speaker' },
];

export function MyCertificatesPanel({
  certificates,
  meta,
  loading,
  error,
  roleFilter,
  onRoleFilterChange,
  onPageChange,
  onShare,
  onRetry,
}: MyCertificatesPanelProps) {
  const totalCount = meta?.total_items ?? certificates.length;

  return (
    <Card data-slot="my-certificates-panel">
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 mb-4">
        <div>
          <h2 className="section-title m-0 flex items-center gap-2">
            <Award className="size-5" aria-hidden="true" />
            Earned certificates
          </h2>
          <p className="ui-m-0 mt-1 text-sm text-text-muted">
            Verified attendance and speaker credentials for completed events.
          </p>
        </div>

        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          <Badge tone="ink">{totalCount} issued</Badge>
          <div className="ui-inline-flex ui-items-center ui-gap-1" role="group" aria-label="Filter certificates by role">
            {FILTER_OPTIONS.map((opt) => (
              <Button
                key={opt.value}
                type="button"
                size="sm"
                variant={roleFilter === opt.value ? 'primary' : 'outline'}
                aria-pressed={roleFilter === opt.value}
                onClick={() => onRoleFilterChange(opt.value)}
              >
                {opt.label}
              </Button>
            ))}
          </div>
        </div>
      </div>

      {error ? (
        <Alert
          tone="destructive"
          title="Could not load certificates"
          action={
            <Button type="button" size="sm" variant="outline" onClick={onRetry}>
              <RefreshCw className="size-3.5" aria-hidden="true" />
              Retry
            </Button>
          }
        >
          {error}
        </Alert>
      ) : loading ? (
        <LoadingState label="Loading certificates…" />
      ) : certificates.length === 0 ? (
        <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4 ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
          <p className="ui-m-0 text-sm text-text-muted">
            {roleFilter === 'all'
              ? 'No certificates issued yet. Checked-in attendees and approved speakers unlock certificates once an event completes.'
              : `No ${roleFilter} certificates found yet.`}
          </p>
          <Button asChild size="sm" variant="outline">
            <Link to="/events">Browse events</Link>
          </Button>
        </div>
      ) : (
        <>
          <div className="grid grid-cols-1 ui-gap-3 lg:grid-cols-2">
            {certificates.map((cert) => {
              const isSpeaker = cert.role_kind === 'speaker';
              return (
                <article
                  key={cert.id}
                  className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4 ui-flex ui-flex-col ui-gap-3"
                >
                  <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-2">
                    <div className="min-w-0 flex-1">
                      <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 mb-1">
                        <Badge tone={isSpeaker ? 'ink' : 'outline'}>
                          {isSpeaker ? 'Speaker Certificate' : 'Attendance Certificate'}
                        </Badge>
                      </div>
                      <h3 className="ui-m-0 text-base font-semibold text-text-strong break-words">
                        {cert.event_title}
                      </h3>
                      {cert.topic_title ? (
                        <p className="ui-m-0 mt-1 text-xs font-medium text-text-default">
                          Talk: {cert.topic_title}
                        </p>
                      ) : null}
                      <p className="ui-m-0 mt-1 text-xs text-text-muted tabular-nums">
                        {formatDateRange(cert.event_starts_at, cert.event_ends_at)} · Issued{' '}
                        {formatEventDateTime(cert.issued_at)}
                      </p>
                    </div>
                  </div>

                  <div className="rounded-sm border border-solid border-border-hairline bg-surface-base px-3 py-2 ui-text-xs text-text-default ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
                    <span>
                      Code: <strong className="font-mono">{cert.certificate_code}</strong>
                    </span>
                    <Link
                      to={`/certificates/${encodeURIComponent(cert.certificate_code)}`}
                      className="ui-inline-flex ui-items-center gap-1 font-medium text-text-strong underline underline-offset-4"
                    >
                      Verify
                      <ExternalLink className="size-3" aria-hidden="true" />
                    </Link>
                  </div>

                  <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                    <Button type="button" size="sm" onClick={() => onShare(cert)}>
                      <Share2 className="size-3.5" aria-hidden="true" />
                      Share card
                    </Button>
                    <Button asChild size="sm" variant="outline">
                      <Link
                        to={`/me/participations/${encodeURIComponent(cert.participation_id)}/certificate`}
                      >
                        View certificate
                      </Link>
                    </Button>
                  </div>
                </article>
              );
            })}
          </div>
          {meta ? <Pagination meta={meta} onPageChange={onPageChange} /> : null}
        </>
      )}
    </Card>
  );
}

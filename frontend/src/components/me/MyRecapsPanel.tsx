import { CheckCircle2, RefreshCw, Share2, Sparkles } from 'lucide-react';
import { Link } from 'react-router-dom';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import { formatDateRange, formatEventDateTime } from '../../lib/format';
import type { MyEventRecapSummaryView, PageMeta } from '../../types/api';

export interface MyRecapsPanelProps {
  recaps: MyEventRecapSummaryView[];
  meta: PageMeta | null;
  loading: boolean;
  error: string | null;
  onPageChange: (page: number) => void;
  onShare: (recap: MyEventRecapSummaryView) => void;
  onRetry: () => void;
}

export function MyRecapsPanel({
  recaps,
  meta,
  loading,
  error,
  onPageChange,
  onShare,
  onRetry,
}: MyRecapsPanelProps) {
  const totalCount = meta?.total_items ?? recaps.length;

  return (
    <Card data-slot="my-recaps-panel">
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 mb-4">
        <div>
          <h2 className="section-title m-0 flex items-center gap-2">
            <Sparkles className="size-5" aria-hidden="true" />
            Event recaps
          </h2>
          <p className="ui-m-0 mt-1 text-sm text-text-muted">
            Personal attendance summaries and highlights from your completed events.
          </p>
        </div>
        <Badge tone="ink">{totalCount} generated</Badge>
      </div>

      {error ? (
        <Alert
          tone="destructive"
          title="Could not load event recaps"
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
        <LoadingState label="Loading event recaps…" />
      ) : recaps.length === 0 ? (
        <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4 ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
          <p className="ui-m-0 text-sm text-text-muted">
            No personal event recaps generated yet. Open a completed event&apos;s After this event
            section to generate your recap.
          </p>
          <Button asChild size="sm" variant="outline">
            <Link to="/me">View My events</Link>
          </Button>
        </div>
      ) : (
        <>
          <div className="grid grid-cols-1 ui-gap-3 lg:grid-cols-2">
            {recaps.map((recap) => (
              <article
                key={recap.id}
                className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4 ui-flex ui-flex-col ui-gap-3"
              >
                <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-2">
                  <div className="min-w-0 flex-1">
                    <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 mb-1">
                      <Badge tone="ink">{recap.summary.role_summary}</Badge>
                      {recap.summary.checked_in ? (
                        <Badge tone="outline">
                          <CheckCircle2 className="size-3" aria-hidden="true" />
                          Checked in
                        </Badge>
                      ) : null}
                    </div>
                    <h3 className="ui-m-0 text-base font-semibold text-text-strong break-words">
                      {recap.event_title}
                    </h3>
                    <p className="ui-m-0 mt-1 text-xs text-text-muted tabular-nums">
                      {formatDateRange(recap.event_starts_at, recap.event_ends_at)} · Updated{' '}
                      {formatEventDateTime(recap.generated_at)}
                    </p>
                  </div>
                </div>

                <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 text-xs text-text-default">
                  <span className="rounded-sm border border-solid border-border-hairline bg-surface-base px-2.5 py-1 tabular-nums">
                    {recap.summary.talks.length} talk{recap.summary.talks.length === 1 ? '' : 's'}
                  </span>
                  <span className="rounded-sm border border-solid border-border-hairline bg-surface-base px-2.5 py-1 tabular-nums">
                    {recap.summary.questions_asked_count} Q&amp;A
                  </span>
                  <span className="rounded-sm border border-solid border-border-hairline bg-surface-base px-2.5 py-1 tabular-nums">
                    {recap.summary.badges_earned.length} badge
                    {recap.summary.badges_earned.length === 1 ? '' : 's'}
                  </span>
                </div>

                <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                  <Button type="button" size="sm" onClick={() => onShare(recap)}>
                    <Share2 className="size-3.5" aria-hidden="true" />
                    Share recap card
                  </Button>
                  <Button asChild size="sm" variant="outline">
                    <Link to={`/events/${encodeURIComponent(recap.event_id)}#personal-recap`}>
                      Open event recap
                    </Link>
                  </Button>
                </div>
              </article>
            ))}
          </div>
          {meta ? <Pagination meta={meta} onPageChange={onPageChange} /> : null}
        </>
      )}
    </Card>
  );
}

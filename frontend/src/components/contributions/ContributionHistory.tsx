import { useCallback, useEffect, useId, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { getMemberContributionHistory } from '../../lib/contributionsApi';
import { getFriendlyErrorMessage } from '../../lib/errors';
import type { ContributionHistoryItemView, ContributionHistoryView } from '../../types/api';
import { formatSignedPoints } from '../leaderboard/leaderboardFormat';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge } from '../ui/Card';
import { PaginatedList } from '../ui/PaginatedList';

const HISTORY_PAGE_PARAM = 'history_page';

function parseHistoryPage(raw: string | null): number {
  if (!raw || !/^\d{1,4}$/.test(raw)) return 1;
  const page = Number(raw);
  return page >= 1 && page <= 1000 ? page : 1;
}

/** Status text is always written out, never conveyed by color or strike-through alone. */
function historyStatusLabel(item: Pick<ContributionHistoryItemView, 'status' | 'reversed_on'>): string {
  switch (item.status) {
    case 'reversed':
      return item.reversed_on ? `Reversed on ${item.reversed_on}` : 'Reversed';
    case 'replaced':
      return item.reversed_on ? `Replaced on ${item.reversed_on}` : 'Replaced';
    default:
      return 'Counted';
  }
}

function HistoryRow({ item }: { item: ContributionHistoryItemView }) {
  const cancelled = item.status === 'reversed' || item.status === 'replaced';
  const subject = item.event ? (
    item.event.linkable && item.event.id ? (
      <Link to={`/events/${encodeURIComponent(item.event.id)}`} className="text-text-strong underline underline-offset-4">
        {item.event.title}
      </Link>
    ) : (
      <span className="text-text-default">{item.event.title}</span>
    )
  ) : item.topic ? (
    <Link to={`/topic-bank/${encodeURIComponent(item.topic.id)}`} className="text-text-strong underline underline-offset-4">
      {item.topic.title}
    </Link>
  ) : null;

  const content = (
    <>
      <span className="contrib-history-date font-mono text-xs text-text-muted tabular-nums">{item.contributed_on}</span>
      <span className="contrib-history-main">
        <span className="text-sm font-medium text-text-strong">{item.label}</span>
        {subject ? <span className="text-sm">{subject}</span> : null}
        {item.description ? <span className="text-xs text-text-muted">{item.description}</span> : null}
        {item.replaces_earlier_entry ? (
          <span className="text-xs text-text-muted">Replaces an earlier entry</span>
        ) : null}
      </span>
      <span className="contrib-history-points font-mono text-sm font-semibold text-text-strong tabular-nums">
        {formatSignedPoints(item.points)}
      </span>
    </>
  );

  return (
    <li className="contrib-history-row" data-status={item.status}>
      {cancelled ? <del className="contrib-history-content">{content}</del> : <div className="contrib-history-content">{content}</div>}
      <span className="contrib-history-status">
        <Badge tone={cancelled ? 'outline' : 'neutral'}>{historyStatusLabel(item)}</Badge>
      </span>
    </li>
  );
}

/** Newest first, paged with `?history_page=`. Public viewers get counted rows only. */
export function ContributionHistory({ memberId, reloadToken = 0 }: { memberId: string; reloadToken?: number }) {
  const headingId = useId();
  const [searchParams, setSearchParams] = useSearchParams();
  const page = parseHistoryPage(searchParams.get(HISTORY_PAGE_PARAM));
  const [history, setHistory] = useState<ContributionHistoryView | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [retryToken, setRetryToken] = useState(0);

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(async () => {
      if (controller.signal.aborted) return;
      setLoading(true);
      try {
        const res = await getMemberContributionHistory(memberId, { page }, { signal: controller.signal });
        if (controller.signal.aborted) return;
        setHistory(res);
        setError(null);
      } catch (err) {
        if (controller.signal.aborted) return;
        setError(getFriendlyErrorMessage(err));
      } finally {
        if (!controller.signal.aborted) setLoading(false);
      }
    });
    return () => controller.abort();
  }, [memberId, page, reloadToken, retryToken]);

  const changePage = useCallback(
    (next: number) => {
      setSearchParams(
        (prev) => {
          const params = new URLSearchParams(prev);
          if (next > 1) params.set(HISTORY_PAGE_PARAM, String(next));
          else params.delete(HISTORY_PAGE_PARAM);
          return params;
        },
        { preventScrollReset: true },
      );
    },
    [setSearchParams],
  );

  return (
    <section aria-labelledby={headingId} className="flex flex-col gap-3" aria-busy={loading || undefined} data-slot="contribution-history">
      <h3 id={headingId} className="section-title m-0">
        History
      </h3>
      {error ? (
        <Alert
          tone="destructive"
          action={
            <Button type="button" variant="secondary" size="sm" onClick={() => setRetryToken((t) => t + 1)}>
              Try again
            </Button>
          }
        >
          {error}
        </Alert>
      ) : null}
      {history ? (
        <PaginatedList meta={history.meta} onPageChange={changePage}>
          {history.items.length > 0 ? (
            <ol className="contrib-history m-0 p-0">
              {history.items.map((item) => (
                <HistoryRow key={item.id} item={item} />
              ))}
            </ol>
          ) : (
            <p className="m-0 text-sm text-text-muted">No contributions recorded yet.</p>
          )}
        </PaginatedList>
      ) : loading ? (
        <ol className="contrib-history m-0 p-0" aria-hidden="true">
          {Array.from({ length: 4 }, (_, i) => (
            <li key={i} className="contrib-history-row">
              <div className="contrib-history-content lb-skeleton" />
            </li>
          ))}
        </ol>
      ) : null}
    </section>
  );
}

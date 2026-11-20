import { useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { ArrowRight, RotateCcw } from 'lucide-react';
import { apiFetch } from '@/lib/api';
import type { EventSummaryView, ListResponse } from '@/types/api';
import { CommunityHeaderBar } from '@/components/events/CommunityHeaderBar';
import { KpiStrip } from '@/components/events/KpiStrip';
import { DateGroupedEventList } from '@/components/events/DateGroupedEventList';
import { CfpBand } from '@/components/events/CfpBand';
import { FaqSection } from '@/components/events/FaqSection';
import { faqItems } from '@/content/faq';
import { Button } from '@/components/ui/Button';

type HomeData = {
  upcoming: ListResponse<EventSummaryView>;
  completed: ListResponse<EventSummaryView>;
};

function HomeSkeleton() {
  return (
    <div role="status" aria-label="Đang tải sự kiện" className="flex animate-pulse flex-col gap-7 motion-reduce:animate-none">
      <div className="h-ext-64 rounded-md bg-surface-muted" />
      <div className="grid grid-cols-2 gap-2">
        <div className="h-ext-64 rounded-md bg-surface-muted" />
        <div className="h-ext-64 rounded-md bg-surface-muted" />
      </div>
      <div className="h-ext-64 rounded-md bg-surface-muted" />
      <span className="sr-only">Đang tải sự kiện…</span>
    </div>
  );
}

export function HomePage() {
  const [data, setData] = useState<HomeData | null>(null);
  const [error, setError] = useState(false);
  const [retry, setRetry] = useState(0);

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve()
      .then(() => Promise.all([
        apiFetch<ListResponse<EventSummaryView>>('/api/v1/events', {
          query: { status: 'published', page: 1, page_size: 3, sort: 'starts_at' },
          signal: controller.signal,
        }),
        apiFetch<ListResponse<EventSummaryView>>('/api/v1/events', {
          query: { status: 'completed', page: 1, page_size: 1, sort: '-starts_at' },
          signal: controller.signal,
        }),
      ]))
      .then(([upcoming, completed]) => setData({ upcoming, completed }))
      .catch((reason: unknown) => {
        if (!(reason instanceof DOMException && reason.name === 'AbortError')) setError(true);
      });
    return () => controller.abort();
  }, [retry]);

  const cfpEvent = data?.upcoming.data.find((event) => event.speaker_application_window.is_open);

  return (
    <div className="grid grid-cols-4 gap-4 md:grid-cols-8 lg:grid-cols-12">
      <main className="col-span-4 flex min-w-0 flex-col gap-7 md:col-span-8 md:gap-8 lg:col-span-8 lg:col-start-3">
        <div data-slot="upcoming-ticket-banner" aria-hidden="true" />
        <CommunityHeaderBar />
        {error ? (
          <div role="alert" className="rounded-md border border-solid border-status-error-ring bg-status-error-surface p-5 text-sm text-status-error-text">
            <p className="mt-0 mb-4">Chưa tải được sự kiện. Thử lại.</p>
            <Button variant="destructive-outline" onClick={() => setRetry((value) => value + 1)}>
              <RotateCcw className="size-ext-16" aria-hidden="true" />
              Tải lại
            </Button>
          </div>
        ) : !data ? (
          <HomeSkeleton />
        ) : (
          <>
            <KpiStrip items={[
              { label: 'Sự kiện sắp tới', value: data.upcoming.meta.total_items },
              { label: 'Sự kiện đã tổ chức', value: data.completed.meta.total_items },
            ]} />
            <section aria-labelledby="upcoming-events-title">
              <div className="mb-5 flex items-center justify-between gap-4">
                <h2 id="upcoming-events-title" className="m-0 text-balance text-lg font-semibold leading-heading tracking-heading text-text-strong">
                  Sắp diễn ra
                </h2>
                <Link to="/events" className="inline-flex min-h-ext-48 items-center gap-2 rounded-lg px-3 text-sm font-medium text-text-strong hover:bg-surface-muted focus-visible:outline-none focus-visible:shadow-focus active:bg-surface-hover">
                  Xem tất cả <ArrowRight className="size-ext-16" aria-hidden="true" />
                </Link>
              </div>
              {data.upcoming.data.length > 0 ? (
                <DateGroupedEventList events={data.upcoming.data} />
              ) : (
                <div className="rounded-md border border-solid border-border-hairline bg-surface-base p-5 shadow-card">
                  <p className="m-0 text-text-muted">Chưa có sự kiện sắp tới.</p>
                </div>
              )}
            </section>
            {cfpEvent ? <CfpBand event={cfpEvent} /> : null}
            <FaqSection items={faqItems} />
          </>
        )}
      </main>
    </div>
  );
}

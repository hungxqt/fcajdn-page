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
import { HomeUpcomingTicket } from '@/components/tickets/HomeUpcomingTicket';
import { HeroVideoSection } from '@/components/home/HeroVideoSection';

type HomeData = {
  upcoming: ListResponse<EventSummaryView>;
  completed: ListResponse<EventSummaryView>;
};

function HomeSkeleton() {
  return (
    <div role="status" aria-label="Đang tải sự kiện" className="ui-flex ui-flex-col ui-gap-6 animate-pulse motion-reduce:animate-none">
      <div className="h-ext-64 rounded-md bg-surface-muted" />
      <div className="grid grid-cols-2 ui-gap-2">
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
    <>
      <HeroVideoSection />
      <div className="grid grid-cols-4 ui-gap-4 md:grid-cols-8 lg:grid-cols-12">
        <div className="col-span-4 ui-flex ui-flex-col ui-gap-6 min-w-0 md:col-span-8 lg:col-span-8 lg:col-start-3">
        <div data-slot="upcoming-ticket-banner">
          <HomeUpcomingTicket />
        </div>
        <CommunityHeaderBar />
        {error ? (
          <div role="alert" className="rounded-md border border-solid border-status-error-ring bg-status-error-surface p-5 text-sm text-status-error-text">
            <p className="ui-m-0 ui-mb-ext-16">Chưa tải được sự kiện. Thử lại.</p>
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
              <div className="grid grid-cols-2 ui-gap-4 pb-5">
                <h2 id="upcoming-events-title" className="ui-m-0 self-center text-balance text-lg font-semibold leading-heading tracking-heading text-text-strong">
                  Sắp diễn ra
                </h2>
                <Link to="/events" className="ui-flex ui-items-center ui-gap-2 min-h-ext-48 justify-self-end rounded-lg px-3 text-sm font-medium text-text-strong hover:bg-surface-muted focus-visible:outline-hidden focus-visible:shadow-focus active:bg-surface-hover" data-slot="view-all-events">
                  Xem tất cả <ArrowRight className="size-ext-16" aria-hidden="true" />
                </Link>
              </div>
              {data.upcoming.data.length > 0 ? (
                <DateGroupedEventList events={data.upcoming.data} headingLevel={3} />
              ) : (
                <div className="rounded-md border border-solid border-border-hairline bg-surface-base p-5 shadow-card">
                  <p className="ui-m-0 text-text-muted">Chưa có sự kiện sắp tới.</p>
                </div>
              )}
            </section>
            {cfpEvent ? <CfpBand event={cfpEvent} /> : null}
            <FaqSection items={faqItems} />
          </>
        )}
        </div>
      </div>
    </>
  );
}

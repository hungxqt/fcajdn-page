import { useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { ArrowRight, RotateCcw } from 'lucide-react';
import { apiFetch } from '@/lib/api';
import type { EventSummaryView, ListResponse } from '@/types/api';
import { EventGridCard } from '@/components/events/EventGridCard';
import { FeaturedMeetingCard } from '@/components/events/FeaturedMeetingCard';
import { WhatWeDoSection } from '@/components/home/WhatWeDoSection';
import { BecomeSpeakerSection } from '@/components/home/BecomeSpeakerSection';
import { FaqSection } from '@/components/events/FaqSection';
import { faqItems } from '@/content/faq';
import { Button } from '@/components/ui/Button';
import { HomeUpcomingTicket } from '@/components/tickets/HomeUpcomingTicket';
import { HeroVideoSection } from '@/components/home/HeroVideoSection';
import { useDocumentTitle } from '@/lib/useDocumentTitle';

const MEETING_CARDS = 3;

function HomeSkeleton() {
  return (
    <div role="status" aria-label="Loading meetings" className="ui-flex ui-flex-col ui-gap-6 animate-pulse motion-reduce:animate-none">
      <div className="h-ext-64 rounded-md bg-surface-muted" />
      <div className="grid grid-cols-1 ui-gap-4 md:grid-cols-3">
        <div className="h-ext-64 rounded-md bg-surface-muted" />
        <div className="h-ext-64 rounded-md bg-surface-muted" />
        <div className="h-ext-64 rounded-md bg-surface-muted" />
      </div>
      <span className="sr-only">Loading meetings…</span>
    </div>
  );
}

export function HomePage() {
  useDocumentTitle(null);
  /** Published meetings, soonest first: [0] is featured, the rest fill the Meetings grid. */
  const [upcoming, setUpcoming] = useState<EventSummaryView[] | null>(null);
  const [error, setError] = useState(false);
  const [retry, setRetry] = useState(0);

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve()
      .then(() =>
        apiFetch<ListResponse<EventSummaryView>>('/api/v1/events', {
          query: { status: 'published', page: 1, page_size: MEETING_CARDS + 1, sort: 'starts_at' },
          signal: controller.signal,
        }),
      )
      .then((result) => {
        setError(false);
        setUpcoming(result.data.slice(0, MEETING_CARDS + 1));
      })
      .catch((reason: unknown) => {
        if (!(reason instanceof DOMException && reason.name === 'AbortError')) setError(true);
      });
    return () => controller.abort();
  }, [retry]);

  const featured = upcoming?.[0];
  const meetings = upcoming?.slice(1) ?? [];
  const cfpEvent = upcoming?.find((event) => event.speaker_application_window.is_open);

  return (
    <>
      <HeroVideoSection />
      <div className="ui-flex ui-flex-col ui-gap-6 min-w-0">
        <div data-slot="upcoming-ticket-banner">
          <HomeUpcomingTicket />
        </div>

        {error ? (
          <div role="alert" className="rounded-md border border-solid border-status-error-ring bg-status-error-surface p-5 text-sm text-status-error-text">
            <p className="ui-m-0 ui-mb-ext-16">Could not load meetings. Please try again.</p>
            <Button variant="destructive-outline" onClick={() => setRetry((value) => value + 1)}>
              <RotateCcw className="size-ext-16" aria-hidden="true" />
              Try again
            </Button>
          </div>
        ) : !upcoming ? (
          <HomeSkeleton />
        ) : (
          <>
            {featured ? <FeaturedMeetingCard event={featured} /> : null}

            <section aria-labelledby="meetings-title" className="pt-6 md:pt-8">
              <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-4 pb-5">
                <h2 id="meetings-title" className="ui-m-0 text-balance text-2xl font-semibold leading-heading tracking-heading text-text-strong">
                  Events
                </h2>
                <Link to="/events" className="ui-flex ui-items-center ui-gap-2 min-h-ext-48 rounded-lg px-3 text-sm font-medium text-text-strong hover:bg-surface-muted focus-visible:outline-hidden focus-visible:shadow-focus active:bg-surface-hover" data-slot="view-all-events">
                  View all <ArrowRight className="size-ext-16" aria-hidden="true" />
                </Link>
              </div>

              {meetings.length > 0 ? (
                <ul className="ui-m-0 grid grid-cols-1 ui-gap-4 p-0 md:grid-cols-3" data-slot="home-event-grid">
                  {meetings.map((event) => (
                    <EventGridCard key={event.id} event={event} />
                  ))}
                </ul>
              ) : (
                <div className="rounded-md border border-solid border-border-hairline bg-surface-base p-5 shadow-card">
                  <p className="ui-m-0 text-text-muted">
                    {featured ? 'No other meetings scheduled yet.' : 'No upcoming meetings yet.'}
                  </p>
                </div>
              )}
            </section>

          </>
        )}
        <WhatWeDoSection />
        <BecomeSpeakerSection cfpEvent={cfpEvent} />
        <FaqSection items={faqItems} />
      </div>
    </>
  );
}

import { useCallback, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { ArrowRight, RotateCcw } from 'lucide-react';
import { apiFetch } from '@/lib/api';
import type { EventSummaryView, EventView, ListResponse } from '@/types/api';
import { useAuth } from '@/context/AuthContext';
import { useEventStream } from '@/hooks/useEventStream';
import { EventGridCard } from '@/components/events/EventGridCard';
import { FeaturedMeetingCard } from '@/components/events/FeaturedMeetingCard';
import { RecommendedEventsSection } from '@/components/events/RecommendedEventsSection';
import { WhatWeDoSection } from '@/components/home/WhatWeDoSection';
import { BecomeSpeakerSection } from '@/components/home/BecomeSpeakerSection';
import { CommunityPartnersSection } from '@/components/sponsors/CommunityPartnersSection';
import { FaqSection } from '@/components/events/FaqSection';
import { faqItems } from '@/content/faq';
import { Button } from '@/components/ui/Button';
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
  const { user, status } = useAuth();
  // The public list carries no per-viewer data, so the featured card asks the detail endpoint who the viewer is.
  const [viewerState, setViewerState] = useState<{ id: string; viewer: EventView['viewer'] } | null>(null);
  const [retry, setRetry] = useState(0);

  const upcomingRef = useRef(upcoming);
  useEffect(() => {
    upcomingRef.current = upcoming;
  }, [upcoming]);

  const loadUpcoming = useCallback((signal?: AbortSignal, silent = false) => {
    Promise.resolve()
      .then(() =>
        apiFetch<ListResponse<EventSummaryView>>('/api/v1/events', {
          query: { status: 'published', page: 1, page_size: MEETING_CARDS + 1, sort: 'starts_at' },
          signal,
        }),
      )
      .then((result) => {
        if (!signal?.aborted) {
          setError(false);
          setUpcoming(result.data.slice(0, MEETING_CARDS + 1));
        }
      })
      .catch((reason: unknown) => {
        if (!(reason instanceof DOMException && reason.name === 'AbortError') && !silent) {
          if (upcomingRef.current === null) setError(true);
        }
      });
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    loadUpcoming(controller.signal, false);
    return () => controller.abort();
  }, [loadUpcoming, retry]);

  const featured = upcoming?.[0];
  const featuredId = featured?.id;
  const signedIn = Boolean(user);
  const authReady = status !== 'loading';

  const loadFeaturedViewer = useCallback(
    (signal?: AbortSignal) => {
      if (!signedIn || !featuredId) return;
      apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(featuredId)}`, { signal })
        .then((detail) => {
          if (!signal?.aborted) {
            setViewerState({ id: featuredId, viewer: detail.viewer ?? null });
          }
        })
        .catch(() => undefined);
    },
    [signedIn, featuredId],
  );

  useEffect(() => {
    if (!signedIn || !featuredId) return undefined;
    const controller = new AbortController();
    loadFeaturedViewer(controller.signal);
    return () => controller.abort();
  }, [loadFeaturedViewer, signedIn, featuredId]);

  useEventStream({
    module: 'realtime.public_events',
    topics: ['public:events'],
    onEvent: () => {
      loadUpcoming(undefined, true);
      if (signedIn && featuredId) loadFeaturedViewer();
    },
    onResync: () => {
      loadUpcoming(undefined, true);
      if (signedIn && featuredId) loadFeaturedViewer();
    },
  });

  useEventStream({
    module: 'realtime.attendee_registration',
    topics: ['me:registrations'],
    enabled: signedIn && Boolean(featuredId),
    onEvent: () => loadFeaturedViewer(),
    onResync: () => loadFeaturedViewer(),
  });
  const featuredViewer = signedIn && viewerState && viewerState.id === featuredId ? viewerState.viewer : null;
  const meetings = upcoming?.slice(1) ?? [];
  const cfpEvent = upcoming?.find((event) => event.speaker_application_window.is_open);

  return (
    <>
      <HeroVideoSection />
      <div className="ui-flex ui-flex-col ui-gap-6 min-w-0">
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
            {featured ? <FeaturedMeetingCard event={featured} viewer={featuredViewer} /> : null}

            <section aria-labelledby="meetings-title" className="py-6 md:py-8">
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

            {signedIn ? (
              <RecommendedEventsSection
                variant="home"
                authReady={authReady}
                user={user}
                limit={3}
              />
            ) : null}

          </>
        )}
        <WhatWeDoSection />
        <BecomeSpeakerSection cfpEvent={cfpEvent} />
        <CommunityPartnersSection />
        <FaqSection items={faqItems} />
      </div>
    </>
  );
}

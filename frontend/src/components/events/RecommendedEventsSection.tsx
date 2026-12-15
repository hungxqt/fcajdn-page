import { useCallback, useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { ArrowRight, Sparkles } from 'lucide-react';
import type { EventRecommendationsResponse, UserView } from '@/types/api';
import { getEventRecommendations } from '@/lib/api';
import { ACCOUNT_PATHS } from '@/lib/redirect';
import { useEventStream } from '@/hooks/useEventStream';
import { RecommendedEventCard } from './RecommendedEventCard';

export interface RecommendedEventsSectionProps {
  variant: 'discovery' | 'home';
  authReady: boolean;
  user: UserView | null;
  limit?: number;
  hidden?: boolean;
}

interface FetchState {
  key: string;
  response: EventRecommendationsResponse | null;
  failed: boolean;
}

export function RecommendedEventsSection({
  variant,
  authReady,
  user,
  limit,
  hidden = false,
}: RecommendedEventsSectionProps) {
  const effectiveLimit = limit ?? (variant === 'home' ? 3 : 6);
  const userId = user?.id ?? 'guest';
  const personalizationEnabled = user?.personalization_enabled ?? true;
  const interestsKey = (user?.technical_interests ?? []).join(',');
  const fetchKey = `${variant}:${effectiveLimit}:${String(authReady)}:${userId}:${String(personalizationEnabled)}:${interestsKey}`;

  const [state, setState] = useState<FetchState | null>(null);

  const loadRecommendations = useCallback(
    (signal?: AbortSignal) =>
      getEventRecommendations({ limit: effectiveLimit }, signal)
        .then((response) => {
          if (!signal?.aborted) {
            setState({ key: fetchKey, response, failed: false });
          }
        })
        .catch((err: unknown) => {
          if (err instanceof DOMException && err.name === 'AbortError') return;
          if (!signal?.aborted) {
            setState((prev) =>
              prev?.key === fetchKey ? prev : { key: fetchKey, response: null, failed: true },
            );
          }
        }),
    [effectiveLimit, fetchKey],
  );

  useEffect(() => {
    if (!authReady || hidden) return undefined;
    if (variant === 'home' && !user) return undefined;

    const controller = new AbortController();
    void loadRecommendations(controller.signal);
    return () => controller.abort();
  }, [authReady, hidden, variant, user, loadRecommendations]);

  useEventStream({
    module: 'realtime.public_events',
    topics: ['public:events'],
    enabled: authReady && !hidden && (variant !== 'home' || Boolean(user)),
    onEvent: () => void loadRecommendations(),
    onResync: () => void loadRecommendations(),
  });

  useEventStream({
    module: 'realtime.community',
    topics: ['me:profile'],
    enabled: authReady && !hidden && Boolean(user),
    onEvent: () => void loadRecommendations(),
    onResync: () => void loadRecommendations(),
  });

  if (!authReady || hidden) {
    return null;
  }

  if (variant === 'home' && !user) {
    return null;
  }

  const current = state?.key === fetchKey ? state : null;
  const loading = current === null;

  if (loading) {
    if (variant === 'home') return null;
    return (
      <section
        aria-label="Loading recommended events"
        aria-busy="true"
        className="mb-8 border-b border-solid border-border-hairline pb-8"
        data-slot="recommended-events-loading"
      >
        <div className="mb-4 h-6 w-48 rounded-md bg-surface-muted animate-pulse motion-reduce:animate-none" />
        <div className="grid grid-cols-1 ui-gap-4 md:grid-cols-2 lg:grid-cols-3">
          {[0, 1, 2].map((slot) => (
            <div
              key={slot}
              className="h-56 rounded-md border border-solid border-border-hairline bg-surface-muted animate-pulse motion-reduce:animate-none"
            />
          ))}
        </div>
      </section>
    );
  }

  const response = current.response;
  if (current.failed || !response) {
    return null;
  }

  if (!Array.isArray(response.data)) {
    return null;
  }

  if (variant === 'home') {
    if (response.mode !== 'personalized' || response.data.length === 0) {
      return null;
    }
    return (
      <section
        aria-labelledby="home-recommended-title"
        className="py-6 md:py-8 border-t border-solid border-border-hairline"
        data-slot="home-recommended-events"
      >
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-4 pb-5">
          <div>
            <h2
              id="home-recommended-title"
              className="ui-m-0 text-balance text-2xl font-semibold leading-heading tracking-heading text-text-strong"
            >
              Recommended for you
            </h2>
            <p className="ui-m-0 mt-1 text-sm text-text-muted">
              Upcoming events matched to your interests, followed series, and activity.
            </p>
          </div>
          <Link
            to="/events"
            className="inline-flex min-h-9 items-center gap-1.5 text-sm font-medium text-text-strong underline-offset-4 hover:underline focus-visible:outline-hidden focus-visible:shadow-focus"
          >
            Browse all events <ArrowRight className="size-ext-16" aria-hidden="true" />
          </Link>
        </div>
        <ul className="ui-m-0 grid grid-cols-1 ui-gap-4 p-0 md:grid-cols-3">
          {response.data.slice(0, effectiveLimit).map((item) => (
            <RecommendedEventCard key={item.id} item={item} />
          ))}
        </ul>
      </section>
    );
  }

  if (response.mode !== 'opted_out' && response.data.length === 0) {
    return null;
  }

  const isSignedIn = Boolean(user);
  const headingText =
    response.mode === 'opted_out'
      ? 'Upcoming events (chronological)'
      : response.mode === 'popular_fallback'
        ? 'Popular upcoming events'
        : 'Recommended for you';

  const subtitleText =
    response.mode === 'opted_out'
      ? 'Personalization is turned off. Upcoming events are shown in chronological order without using your profile or history.'
      : response.mode === 'popular_fallback'
        ? 'Trending events across the FCAJ Da Nang community.'
        : 'Picked from your AWS interests, followed series or topics, Topic Bank votes, and event history.';

  return (
    <section
      aria-labelledby="discovery-recommended-title"
      className="mb-8 border-b border-solid border-border-hairline pb-8"
      data-slot="recommended-events-section"
      data-recommendation-mode={response.mode}
    >
      <div className="ui-flex ui-flex-wrap ui-items-end ui-justify-between ui-gap-4 pb-4">
        <div className="max-w-2xl">
          <div className="ui-flex ui-items-center ui-gap-2">
            <Sparkles className="size-ext-16 text-text-muted shrink-0" aria-hidden="true" />
            <h2
              id="discovery-recommended-title"
              className="ui-m-0 text-balance text-xl font-semibold leading-heading tracking-heading text-text-strong md:text-2xl"
            >
              {headingText}
            </h2>
          </div>
          <p className="ui-m-0 mt-1 text-sm text-text-muted">{subtitleText}</p>
        </div>
        {isSignedIn ? (
          <Link
            to={`${ACCOUNT_PATHS.profile}#personalization`}
            className="inline-flex min-h-9 items-center text-xs font-medium text-text-strong underline underline-offset-4 hover:text-text-default focus-visible:outline-hidden focus-visible:shadow-focus"
          >
            {response.mode === 'opted_out'
              ? 'Manage personalization'
              : 'Personalization preferences'}
          </Link>
        ) : null}
      </div>

      {isSignedIn && response.mode === 'popular_fallback' && !response.has_profile_interests ? (
        <div
          className="mb-4 ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-muted p-4 text-sm text-text-default"
          data-slot="recommendations-cold-start-prompt"
        >
          <p className="ui-m-0">
            Choose up to 8 AWS &amp; cloud topics in your profile to get tailored event
            recommendations.
          </p>
          <Link
            to={`${ACCOUNT_PATHS.profile}#technical-interests`}
            className="inline-flex min-h-11 items-center rounded-md border border-solid border-border-default bg-surface-base px-3 py-1.5 text-sm font-medium text-text-strong hover:bg-surface-hover focus-visible:outline-hidden focus-visible:shadow-focus"
          >
            Set interests in Profile
          </Link>
        </div>
      ) : null}

      {response.data.length > 0 ? (
        <ul className="ui-m-0 grid grid-cols-1 ui-gap-4 p-0 md:grid-cols-2 lg:grid-cols-3">
          {response.data.map((item) => (
            <RecommendedEventCard key={item.id} item={item} />
          ))}
        </ul>
      ) : null}
    </section>
  );
}

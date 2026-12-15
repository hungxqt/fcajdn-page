import { Link } from 'react-router-dom';
import { ArrowRight } from 'lucide-react';
import type { UserView } from '@/types/api';
import { RecommendedEventCard } from './RecommendedEventCard';
import { useEventRecommendations } from './useEventRecommendations';

export function RecommendedEventsSection({
  authReady,
  user,
  limit = 3,
}: {
  authReady: boolean;
  user: UserView | null;
  limit?: number;
}) {
  const response = useEventRecommendations(user, limit, authReady && Boolean(user));
  if (response?.mode !== 'personalized' || response.data.length === 0) return null;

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
        {response.data.slice(0, limit).map((item) => (
          <RecommendedEventCard key={item.id} item={item} />
        ))}
      </ul>
    </section>
  );
}

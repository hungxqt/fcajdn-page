import { useCallback, useEffect, useState } from 'react';
import { ExternalLink, Sparkles } from 'lucide-react';
import { Badge, Card } from '@/components/ui/Card';
import { useEventStream } from '@/hooks/useEventStream';
import { listEventSponsors } from '@/lib/sponsorsApi';
import { EVENT_SPONSOR_TIER_META, groupEventSponsorsByTier } from '@/lib/sponsors';
import { toSafeHttpsHref } from '@/lib/validation';
import type { EventSponsorPublicView } from '@/types/api';
import { SponsorLogoImage } from './SponsorLogoImage';

export interface EventSponsorsSectionProps {
  eventId: string;
  /**
   * - `full`: Tier-grouped showcase cards for the Event Detail page.
   * - `recap`: Compact "Supported by" band shown below After this event on completed events.
   */
  variant?: 'full' | 'recap';
  /** Optional preloaded items (useful in Storybook/tests or to skip redundant fetches). */
  initialItems?: EventSponsorPublicView[] | null;
}

export function EventSponsorsSection({
  eventId,
  variant = 'full',
  initialItems,
}: EventSponsorsSectionProps) {
  const [fetchedItems, setFetchedItems] = useState<EventSponsorPublicView[] | null>(
    null,
  );

  const loadSponsors = useCallback(
    (signal?: AbortSignal, silent = false) => {
      listEventSponsors(eventId, signal)
        .then((data) => {
          if (!signal?.aborted) {
            setFetchedItems(data);
          }
        })
        .catch(() => {
          // Non-blocking showcase: hide silently when unavailable rather than breaking event detail.
          if (!signal?.aborted && !silent) {
            setFetchedItems([]);
          }
        });
    },
    [eventId],
  );

  useEffect(() => {
    if (initialItems !== undefined) {
      return undefined;
    }
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        loadSponsors(controller.signal, false);
      }
    });
    return () => controller.abort();
  }, [initialItems, loadSponsors]);

  useEventStream({
    module: 'realtime.community',
    topics: [`event:${eventId}:sponsors`],
    enabled: initialItems === undefined,
    onEvent: () => loadSponsors(undefined, true),
    onResync: () => loadSponsors(undefined, true),
  });

  const items = initialItems !== undefined ? initialItems : fetchedItems;
  if (!items || items.length === 0) {
    return null;
  }

  const groups = groupEventSponsorsByTier(items);
  if (groups.length === 0) {
    return null;
  }

  if (variant === 'recap') {
    const flatOrdered = groups.flatMap((group) => group.items);
    const recapHeadingId = `event-sponsors-recap-heading-${eventId}`;
    return (
      <section
        aria-labelledby={recapHeadingId}
        data-slot="event-sponsors-recap"
        className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4 ui-flex ui-flex-col ui-gap-3"
      >
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
          <h2 id={recapHeadingId} className="ui-m-0 ui-text-sm font-semibold text-text-strong">
            Supported by
          </h2>
          <span className="ui-text-xs text-text-muted">
            Event sponsors &amp; partners
          </span>
        </div>
        <ul className="ui-m-0 list-none p-0 ui-flex ui-flex-wrap ui-gap-3">
          {flatOrdered.map((item) => {
            const safeWebsite = toSafeHttpsHref(item.sponsor.website_url);
            const tierMeta = EVENT_SPONSOR_TIER_META[item.tier];
            return (
              <li key={item.id} className="min-w-0">
                {safeWebsite ? (
                  <a
                    href={safeWebsite}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="ui-inline-flex min-h-[44px] ui-items-center ui-gap-2.5 rounded-sm border border-solid border-border-hairline bg-surface-base px-3 py-1.5 text-xs font-medium text-text-strong no-underline transition-colors hover:border-border-default hover:bg-surface-hover focus-visible:outline-hidden focus-visible:shadow-focus"
                  >
                    <SponsorLogoImage
                      name={item.sponsor.name}
                      logoUrl={item.sponsor.logo_url}
                      logoWidth={item.sponsor.logo_width}
                      logoHeight={item.sponsor.logo_height}
                      size="sm"
                      decorative
                    />
                    <span className="truncate">{item.sponsor.name}</span>
                    <Badge tone={tierMeta.badgeTone}>{tierMeta.label}</Badge>
                    <ExternalLink size={12} aria-hidden="true" className="shrink-0 text-text-muted" />
                  </a>
                ) : (
                  <div className="ui-inline-flex min-h-[44px] ui-items-center ui-gap-2.5 rounded-sm border border-solid border-border-hairline bg-surface-base px-3 py-1.5 text-xs font-medium text-text-strong">
                    <SponsorLogoImage
                      name={item.sponsor.name}
                      logoUrl={item.sponsor.logo_url}
                      logoWidth={item.sponsor.logo_width}
                      logoHeight={item.sponsor.logo_height}
                      size="sm"
                    />
                    <span>{item.sponsor.name}</span>
                    <Badge tone={tierMeta.badgeTone}>{tierMeta.label}</Badge>
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      </section>
    );
  }

  const headingId = `event-sponsors-heading-${eventId}`;
  return (
    <section aria-labelledby={headingId} data-slot="event-sponsors-section">
      <h2
        id={headingId}
        className="ui-m-0 ui-mb-4 text-lg font-semibold tracking-heading text-text-strong"
      >
        Sponsors &amp; Partners
      </h2>
      <div className="ui-flex ui-flex-col ui-gap-6">
        {groups.map((group) => (
          <div key={group.tier} className="ui-flex ui-flex-col ui-gap-3">
            <h3 className="ui-m-0 ui-text-sm font-semibold text-text-muted">
              {group.meta.groupTitle}
            </h3>
            <ul className="ui-m-0 grid list-none grid-cols-1 ui-gap-4 p-0 sm:grid-cols-2 lg:grid-cols-3">
              {group.items.map((item) => {
                const safeWebsite = toSafeHttpsHref(item.sponsor.website_url);
                const safePromo = toSafeHttpsHref(item.promo_url);
                const promoLabel = item.promo_label?.trim() || 'Learn more';

                return (
                  <li key={item.id} className="min-w-0">
                    <Card compact className="ui-flex h-full ui-flex-col ui-justify-between ui-gap-4">
                      <div className="ui-flex ui-flex-col ui-gap-3">
                        <div className="ui-flex ui-items-start ui-justify-between ui-gap-3">
                          <SponsorLogoImage
                            name={item.sponsor.name}
                            logoUrl={item.sponsor.logo_url}
                            logoWidth={item.sponsor.logo_width}
                            logoHeight={item.sponsor.logo_height}
                            size="md"
                          />
                          <Badge tone={group.meta.badgeTone}>
                            {group.meta.label}
                          </Badge>
                        </div>

                        <div className="min-w-0 ui-flex ui-flex-col ui-gap-1">
                          {safeWebsite ? (
                            <a
                              href={safeWebsite}
                              target="_blank"
                              rel="noopener noreferrer"
                              className="ui-inline-flex min-h-[44px] ui-items-center ui-gap-1.5 text-base font-semibold text-text-strong no-underline hover:underline focus-visible:outline-hidden focus-visible:shadow-focus"
                            >
                              <span className="wrap-anywhere">{item.sponsor.name}</span>
                              <ExternalLink size={14} aria-hidden="true" className="shrink-0 text-text-muted" />
                            </a>
                          ) : (
                            <div className="text-base font-semibold text-text-strong wrap-anywhere">
                              {item.sponsor.name}
                            </div>
                          )}

                          {item.custom_note ? (
                            <p className="ui-m-0 ui-text-sm font-medium text-text-default wrap-anywhere">
                              {item.custom_note}
                            </p>
                          ) : null}
                          {item.sponsor.description ? (
                            <p className="ui-m-0 ui-text-sm text-text-muted wrap-anywhere">
                              {item.sponsor.description}
                            </p>
                          ) : null}
                        </div>
                      </div>

                      {safePromo ? (
                        <div className="border-0 border-t border-solid border-border-hairline pt-3">
                          <a
                            href={safePromo}
                            target="_blank"
                            rel="noopener noreferrer"
                            className="ui-inline-flex min-h-[44px] ui-items-center ui-gap-1.5 rounded-lg border border-solid border-border-default bg-surface-base px-3 py-2 text-xs font-medium text-text-strong no-underline transition-colors hover:bg-surface-muted focus-visible:outline-hidden focus-visible:shadow-focus"
                          >
                            <Sparkles size={13} aria-hidden="true" className="shrink-0" />
                            <span className="wrap-anywhere">{promoLabel}</span>
                            <ExternalLink size={12} aria-hidden="true" className="shrink-0 text-text-muted" />
                          </a>
                        </div>
                      ) : null}
                    </Card>
                  </li>
                );
              })}
            </ul>
          </div>
        ))}
      </div>
    </section>
  );
}

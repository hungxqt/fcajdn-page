import { useCallback, useEffect, useState } from 'react';
import { ExternalLink, Sparkles } from 'lucide-react';
import { Badge, Card } from '@/components/ui/Card';
import { useEventStream } from '@/hooks/useEventStream';
import { COMMUNITY_PARTNER_TIER_META } from '@/lib/sponsors';
import { listCommunityPartners } from '@/lib/sponsorsApi';
import { toSafeHttpsHref } from '@/lib/validation';
import type { CommunityPartnerView } from '@/types/api';
import { SponsorLogoImage } from './SponsorLogoImage';

export interface CommunityPartnersSectionProps {
  /** Optional preloaded partners for unit testing. */
  initialPartners?: CommunityPartnerView[] | null;
}

export function CommunityPartnersSection({
  initialPartners,
}: CommunityPartnersSectionProps) {
  const [fetchedPartners, setFetchedPartners] = useState<CommunityPartnerView[] | null>(
    null,
  );

  const loadPartners = useCallback((signal?: AbortSignal, silent = false) => {
    listCommunityPartners(signal)
      .then((data) => {
        if (!signal?.aborted) {
          setFetchedPartners(data);
        }
      })
      .catch(() => {
        if (!signal?.aborted && !silent) {
          setFetchedPartners([]);
        }
      });
  }, []);

  useEffect(() => {
    if (initialPartners !== undefined) {
      return undefined;
    }
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        loadPartners(controller.signal, false);
      }
    });
    return () => controller.abort();
  }, [initialPartners, loadPartners]);

  useEventStream({
    module: 'realtime.community',
    topics: ['public:sponsors'],
    enabled: initialPartners === undefined,
    onEvent: () => loadPartners(undefined, true),
    onResync: () => loadPartners(undefined, true),
  });

  const partners = initialPartners !== undefined ? initialPartners : fetchedPartners;
  const validPartners = (partners ?? []).filter(
    (p): p is CommunityPartnerView =>
      Boolean(
        p &&
          typeof p.id === 'string' &&
          typeof p.name === 'string' &&
          typeof p.community_partner_tier === 'string' &&
          p.community_partner_tier in COMMUNITY_PARTNER_TIER_META,
      ),
  );
  if (validPartners.length === 0) {
    return null;
  }

  return (
    <section
      aria-labelledby="community-partners-title"
      data-slot="community-partners-section"
      className="py-6 md:py-8"
    >
      <div className="ui-flex ui-flex-col ui-gap-1 pb-5">
        <h2
          id="community-partners-title"
          className="ui-m-0 text-balance text-2xl font-semibold leading-heading tracking-heading text-text-strong"
        >
          Community Partners
        </h2>
        <p className="ui-m-0 text-sm text-text-muted">
          Organizations and ecosystem partners supporting AWS First Cloud AI Journey in Da Nang.
        </p>
      </div>

      <ul className="ui-m-0 grid list-none grid-cols-1 ui-gap-4 p-0 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
        {validPartners.map((partner) => {
          const tierMeta = COMMUNITY_PARTNER_TIER_META[partner.community_partner_tier];
          const safeWebsite = toSafeHttpsHref(partner.website_url);
          const safePromo = toSafeHttpsHref(partner.promo_url);
          const promoLabel = partner.promo_label?.trim() || 'Partner offer';

          return (
            <li key={partner.id} className="min-w-0">
              <Card compact className="ui-flex h-full ui-flex-col ui-justify-between ui-gap-4">
                <div className="ui-flex ui-flex-col ui-gap-3">
                  <div className="ui-flex ui-items-start ui-justify-between ui-gap-2">
                    <SponsorLogoImage
                      name={partner.name}
                      logoUrl={partner.logo_url}
                      logoWidth={partner.logo_width}
                      logoHeight={partner.logo_height}
                      size="md"
                    />
                    <Badge tone={tierMeta.badgeTone}>{tierMeta.label}</Badge>
                  </div>

                  <div className="min-w-0 ui-flex ui-flex-col ui-gap-1">
                    {safeWebsite ? (
                      <a
                        href={safeWebsite}
                        target="_blank"
                        rel="noopener noreferrer"
                        className="ui-inline-flex min-h-[44px] ui-items-center ui-gap-1.5 text-base font-semibold text-text-strong no-underline hover:underline focus-visible:outline-hidden focus-visible:shadow-focus"
                      >
                        <span className="wrap-anywhere">{partner.name}</span>
                        <ExternalLink size={14} aria-hidden="true" className="shrink-0 text-text-muted" />
                      </a>
                    ) : (
                      <h3 className="ui-m-0 text-base font-semibold text-text-strong wrap-anywhere">
                        {partner.name}
                      </h3>
                    )}

                    {partner.description ? (
                      <p className="ui-m-0 ui-text-sm text-text-muted wrap-anywhere">
                        {partner.description}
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
    </section>
  );
}

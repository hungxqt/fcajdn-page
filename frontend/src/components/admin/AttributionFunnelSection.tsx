import { useId, useState } from 'react';
import { Link2 } from 'lucide-react';
import { Badge, Card } from '../ui/Card';
import { Button } from '../ui/Button';
import { EmptyState } from '../ui/Feedback';
import { PaginatedList } from '../ui/PaginatedList';
import {
  formatPartnerCategoryLabel,
  formatSelfReportedLabel,
  formatSourceChannelLabel,
} from '../../lib/attribution';
import type { AttributionSummaryView } from '../../types/api';

const PAGE_SIZE = 10;

export interface AttributionFunnelSectionProps {
  title?: string;
  attributionSummary: AttributionSummaryView;
  totalApplicantsHint?: number;
  onManageReferralCodes?: () => void;
  manageButtonLabel?: string;
}

export function AttributionFunnelSection({
  title = 'Discovery & referral attribution',
  attributionSummary,
  totalApplicantsHint,
  onManageReferralCodes,
  manageButtonLabel = 'Manage referral codes & share links',
}: AttributionFunnelSectionProps) {
  const [sourcePage, setSourcePage] = useState(1);
  const headingId = useId();
  const channelsCaptionId = useId();
  const sourcesCaptionId = useId();
  const campaignsCaptionId = useId();

  const totalAttributed = attributionSummary.total_attributed_applicants;
  const totalSources = attributionSummary.top_sources.length;
  const maxSourcePage = Math.max(1, Math.ceil(totalSources / PAGE_SIZE));
  const clampedSourcePage = Math.min(sourcePage, maxSourcePage);
  const visibleSources = attributionSummary.top_sources.slice(
    (clampedSourcePage - 1) * PAGE_SIZE,
    clampedSourcePage * PAGE_SIZE,
  );

  return (
    <Card role="region" aria-labelledby={headingId} className="ui-flex ui-flex-col ui-gap-4">
      <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
        <div className="min-w-0">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <h2 id={headingId} className="section-title ui-m-0">
              {title}
            </h2>
            <Badge tone="neutral" className="tabular-nums">
              {totalAttributed} attributed applicant{totalAttributed === 1 ? '' : 's'}
            </Badge>
            {typeof totalApplicantsHint === 'number' && totalApplicantsHint > 0 ? (
              <Badge tone="neutral" className="tabular-nums">
                {totalApplicantsHint} total applicant{totalApplicantsHint === 1 ? '' : 's'}
              </Badge>
            ) : null}
          </div>
          <p className="ui-m-0 mt-1 ui-text-xs text-text-subtle">
            Attribution tracking active from Phase 2 onward. Single-touch precedence: referral code &gt; UTM &gt; self-reported &gt; direct/organic.
          </p>
        </div>

        {onManageReferralCodes ? (
          <Button variant="outline" size="sm" onClick={onManageReferralCodes}>
            <Link2 className="size-ext-16" aria-hidden="true" />
            {manageButtonLabel}
          </Button>
        ) : null}
      </div>

      {totalAttributed === 0 ? (
        <EmptyState
          title="No attribution data recorded yet"
          description="Applicants who land via ?ref= or ?utm_* links, or answer how they discovered this event, will appear here."
        />
      ) : (
        <div className="ui-flex ui-flex-col ui-gap-5">
          <div>
            <h3 className="ui-m-0 mb-2 text-sm font-semibold text-text-strong">By primary channel</h3>
            <div tabIndex={0} role="region" aria-labelledby={channelsCaptionId} className="wave5-table-wrapper">
              <table className="wave5-table wave5-table-stacked">
                <caption id={channelsCaptionId} className="sr-only">
                  Primary acquisition channels from application through check-in
                </caption>
                <thead>
                  <tr>
                    <th scope="col">Channel</th>
                    <th scope="col">Applied</th>
                    <th scope="col">Confirmed</th>
                    <th scope="col">Checked in</th>
                    <th scope="col">Confirm rate</th>
                    <th scope="col">Show-up rate</th>
                    <th scope="col">Share</th>
                  </tr>
                </thead>
                <tbody>
                  {attributionSummary.by_channel.map((row) => {
                    const sharePct =
                      totalAttributed > 0 ? Math.round((row.applied_count / totalAttributed) * 1000) / 10 : 0;
                    const channelLabel = formatSourceChannelLabel(row.source_channel);
                    return (
                      <tr key={row.source_channel}>
                        <th scope="row">{channelLabel}</th>
                        <td data-label="Applied" className="tabular-nums">
                          {row.applied_count}
                        </td>
                        <td data-label="Confirmed" className="tabular-nums">
                          {row.confirmed_count}
                        </td>
                        <td data-label="Checked in" className="tabular-nums">
                          {row.checked_in_count}
                        </td>
                        <td data-label="Confirm rate" className="tabular-nums">
                          {row.confirm_rate_pct}%
                        </td>
                        <td data-label="Show-up rate" className="tabular-nums">
                          {row.show_up_rate_pct}%
                        </td>
                        <td data-label="Share" className="tabular-nums">
                          <div className="ui-flex ui-items-center ui-gap-2">
                            <progress
                              max={100}
                              value={Math.min(100, Math.max(0, sharePct))}
                              className="h-2 w-20 accent-primary"
                              aria-label={`${channelLabel} share ${sharePct}%`}
                            />
                            <span className="text-xs text-text-muted">{sharePct}%</span>
                          </div>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          </div>

          {attributionSummary.top_sources.length > 0 ? (
            <div>
              <h3 className="ui-m-0 mb-2 text-sm font-semibold text-text-strong">
                Top referral codes, UTM sources &amp; self-reported sources
              </h3>
              <PaginatedList
                meta={{
                  page: clampedSourcePage,
                  page_size: PAGE_SIZE,
                  total_pages: maxSourcePage,
                  total_items: totalSources,
                }}
                onPageChange={setSourcePage}
              >
                <div tabIndex={0} role="region" aria-labelledby={sourcesCaptionId} className="wave5-table-wrapper">
                  <table className="wave5-table wave5-table-stacked">
                    <caption id={sourcesCaptionId} className="sr-only">
                      Top attributed sources ranked by applicant count
                    </caption>
                    <thead>
                      <tr>
                        <th scope="col">Source</th>
                        <th scope="col">Channel</th>
                        <th scope="col">Partner / category</th>
                        <th scope="col">Applied</th>
                        <th scope="col">Confirmed</th>
                        <th scope="col">Checked in</th>
                        <th scope="col">Confirm / show-up</th>
                      </tr>
                    </thead>
                    <tbody>
                      {visibleSources.map((row) => {
                        const displayKey =
                          row.source_channel === 'self_reported'
                            ? formatSelfReportedLabel(row.source_key)
                            : row.label || row.source_key;
                        return (
                          <tr key={`${row.source_channel}:${row.source_key}`}>
                            <th scope="row" className="wrap-anywhere">
                              <div>{displayKey}</div>
                              {displayKey !== row.source_key ? (
                                <div className="font-mono text-xs font-normal text-text-subtle">
                                  {row.source_key}
                                </div>
                              ) : null}
                            </th>
                            <td data-label="Channel">{formatSourceChannelLabel(row.source_channel)}</td>
                            <td data-label="Partner / category">
                              {formatPartnerCategoryLabel(row.partner_category)}
                            </td>
                            <td data-label="Applied" className="tabular-nums">
                              {row.applied_count}
                            </td>
                            <td data-label="Confirmed" className="tabular-nums">
                              {row.confirmed_count}
                            </td>
                            <td data-label="Checked in" className="tabular-nums">
                              {row.checked_in_count}
                            </td>
                            <td data-label="Confirm / show-up" className="tabular-nums">
                              {row.confirm_rate_pct}% / {row.show_up_rate_pct}%
                            </td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                </div>
              </PaginatedList>
            </div>
          ) : null}

          {attributionSummary.top_campaigns.length > 0 ? (
            <details>
              <summary className="min-h-8 cursor-pointer text-sm font-semibold text-text-strong">
                Top UTM campaigns ({attributionSummary.top_campaigns.length})
              </summary>
              <div tabIndex={0} role="region" aria-labelledby={campaignsCaptionId} className="wave5-table-wrapper mt-2">
                <table className="wave5-table wave5-table-stacked">
                  <caption id={campaignsCaptionId} className="sr-only">
                    Top UTM source and campaign combinations
                  </caption>
                  <thead>
                    <tr>
                      <th scope="col">UTM source</th>
                      <th scope="col">UTM campaign</th>
                      <th scope="col">Applied</th>
                      <th scope="col">Confirmed</th>
                      <th scope="col">Checked in</th>
                    </tr>
                  </thead>
                  <tbody>
                    {attributionSummary.top_campaigns.map((camp) => (
                      <tr key={`${camp.utm_source}:${camp.utm_campaign}`}>
                        <th scope="row" className="font-mono text-xs">{camp.utm_source}</th>
                        <td data-label="UTM campaign" className="font-mono text-xs">{camp.utm_campaign}</td>
                        <td data-label="Applied" className="tabular-nums">{camp.applied_count}</td>
                        <td data-label="Confirmed" className="tabular-nums">{camp.confirmed_count}</td>
                        <td data-label="Checked in" className="tabular-nums">{camp.checked_in_count}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </details>
          ) : null}
        </div>
      )}
    </Card>
  );
}

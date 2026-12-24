import { useId } from 'react';
import type { ContributionAdjustmentsView, ContributionBreakdownItemView } from '../../types/api';
import { HorizontalDistributionList } from '../analytics/HorizontalDistributionList';
import { formatSignedPoints } from '../leaderboard/leaderboardFormat';

function entriesLabel(count: number): string {
  return `${count.toLocaleString('en-US')} ${count === 1 ? 'entry' : 'entries'}`;
}

function formatShare(percent: number): string {
  return `${Number.isInteger(percent) ? percent : percent.toFixed(1)}%`;
}

/** Points by kind; shares are over active positive points, adjustments are a separate line. */
export function ContributionBreakdown({
  breakdown,
  adjustments,
}: {
  breakdown: ContributionBreakdownItemView[];
  adjustments: ContributionAdjustmentsView;
}) {
  const headingId = useId();
  return (
    <section aria-labelledby={headingId} className="flex flex-col gap-3" data-slot="contribution-breakdown">
      <h3 id={headingId} className="section-title m-0">
        Breakdown
      </h3>
      <HorizontalDistributionList
        items={breakdown.map((item) => ({
          label: item.label,
          count: item.points,
          secondaryText: `${entriesLabel(item.entries)} · ${formatShare(item.share_percent)}`,
        }))}
        valueSuffix=" points"
        emptyMessage="No contributions recorded yet."
      />
      {adjustments.entries > 0 ? (
        <p className="m-0 text-sm text-text-muted" data-slot="contribution-adjustments">
          Adjustments:{' '}
          <span className="font-mono text-text-strong tabular-nums">
            {formatSignedPoints(adjustments.points)} points
          </span>{' '}
          ({entriesLabel(adjustments.entries)})
        </p>
      ) : null}
    </section>
  );
}

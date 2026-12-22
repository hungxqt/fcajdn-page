import { useId } from 'react';
import type { ContributionTrendPointView } from '../../types/api';
import { PeriodTrendChart } from '../analytics/PeriodTrendChart';

export type TrendMonths = 12 | 24;

const OPTIONS: ReadonlyArray<{ value: TrendMonths; label: string }> = [
  { value: 12, label: '12 months' },
  { value: 24, label: '24 months' },
];

/** Signed points per business month, with a 12/24-month toggle. */
export function ContributionTrend({
  trend,
  months,
  loading,
  onMonthsChange,
}: {
  trend: ContributionTrendPointView[];
  months: TrendMonths;
  loading?: boolean;
  onMonthsChange: (months: TrendMonths) => void;
}) {
  const headingId = useId();
  const name = useId();
  return (
    <section
      aria-labelledby={headingId}
      className="flex flex-col gap-3"
      aria-busy={loading || undefined}
      data-slot="contribution-trend"
      data-months={months}
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h3 id={headingId} className="section-title m-0">
          Monthly trend
        </h3>
        <fieldset className="m-0 min-w-0 border-0 p-0">
          <legend className="sr-only">Trend window</legend>
          <div className="lb-segmented">
            {OPTIONS.map((option) => (
              <label key={option.value} className="lb-segment">
                <input
                  type="radio"
                  name={name}
                  value={option.value}
                  checked={months === option.value}
                  onChange={() => onMonthsChange(option.value)}
                  className="lb-segment-input"
                />
                <span className="lb-segment-label text-sm font-medium">{option.label}</span>
              </label>
            ))}
          </div>
        </fieldset>
      </div>
      <PeriodTrendChart
        variant="single"
        title={`Points per month, last ${months} months`}
        valueLabel="points"
        data={trend.map((point) => ({
          periodKey: point.month,
          value: point.points,
          eventsCount: point.events,
        }))}
        emptyMessage="No points in this window yet."
      />
    </section>
  );
}

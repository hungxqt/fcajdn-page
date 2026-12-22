import { useId } from 'react';
import type { LeaderboardPeriodKind } from '../../lib/contributionsApi';
import { NativeSelect } from '../ui/NativeSelect';
import { monthName } from './leaderboardUrlState';

export interface PeriodSelection {
  period: LeaderboardPeriodKind;
  year: number | null;
  month: number | null;
}

const PERIOD_OPTIONS: ReadonlyArray<{ value: LeaderboardPeriodKind; label: string }> = [
  { value: 'all', label: 'All time' },
  { value: 'year', label: 'Year' },
  { value: 'month', label: 'Month' },
];

export interface PeriodSelectorProps {
  value: PeriodSelection;
  years: number[];
  months: number[];
  /** Default year and month when switching away from all time. */
  current: { year: number; month: number };
  onChange: (next: PeriodSelection) => void;
}

/** Segmented control built on a native radio group, plus native year and month selects. */
export function PeriodSelector({ value, years, months, current, onChange }: PeriodSelectorProps) {
  const name = useId();
  const yearId = useId();
  const monthId = useId();
  const year = value.year ?? current.year;

  const choosePeriod = (period: LeaderboardPeriodKind) => {
    if (period === value.period) return;
    if (period === 'all') {
      onChange({ period, year: null, month: null });
      return;
    }
    const monthsForYear = year === current.year ? current.month : 12;
    onChange({
      period,
      year,
      month: period === 'month' ? Math.min(value.month ?? current.month, monthsForYear) : null,
    });
  };

  return (
    <div className="flex flex-wrap items-end gap-3" data-slot="period-selector">
      <fieldset className="m-0 min-w-0 border-0 p-0">
        <legend className="mb-1 p-0 text-sm font-medium text-text-strong">Period</legend>
        <div className="lb-segmented">
          {PERIOD_OPTIONS.map((option) => (
            <label key={option.value} className="lb-segment">
              <input
                type="radio"
                name={name}
                value={option.value}
                checked={value.period === option.value}
                onChange={() => choosePeriod(option.value)}
                className="lb-segment-input"
              />
              <span className="lb-segment-label text-sm font-medium">{option.label}</span>
            </label>
          ))}
        </div>
      </fieldset>

      {value.period !== 'all' ? (
        <div className="flex flex-col">
          <label htmlFor={yearId} className="mb-1 text-sm font-medium text-text-strong">
            Year
          </label>
          <NativeSelect
            id={yearId}
            value={String(year)}
            onChange={(event) => {
              const nextYear = Number(event.target.value);
              const lastMonth = nextYear === current.year ? current.month : 12;
              onChange({
                period: value.period,
                year: nextYear,
                month: value.period === 'month' ? Math.min(value.month ?? lastMonth, lastMonth) : null,
              });
            }}
          >
            {years.map((option) => (
              <option key={option} value={option}>
                {option}
              </option>
            ))}
          </NativeSelect>
        </div>
      ) : null}

      {value.period === 'month' ? (
        <div className="flex flex-col">
          <label htmlFor={monthId} className="mb-1 text-sm font-medium text-text-strong">
            Month
          </label>
          <NativeSelect
            id={monthId}
            value={String(value.month ?? current.month)}
            onChange={(event) =>
              onChange({ period: 'month', year, month: Number(event.target.value) })
            }
          >
            {months.map((option) => (
              <option key={option} value={option}>
                {monthName(option)}
              </option>
            ))}
          </NativeSelect>
        </div>
      ) : null}
    </div>
  );
}

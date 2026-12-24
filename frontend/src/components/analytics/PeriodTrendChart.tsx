import { useId, useLayoutEffect, useRef } from 'react';

export interface PeriodTrendDatum {
  periodKey: string;
  eventsCount: number;
  uniqueParticipants: number;
  newParticipants: number;
  returningParticipants: number;
  knowledgeSharingHours?: number;
}

/** One month of a single-series chart. `value` is signed; bars use `max(0, value)`. */
export interface PointsTrendDatum {
  periodKey: string;
  value: number;
  eventsCount: number;
}

export interface ParticipantsTrendChartProps {
  variant?: 'participants';
  title: string;
  data: PeriodTrendDatum[];
  primarySeriesLabel?: string;
  secondarySeriesLabel?: string;
  emptyMessage?: string;
}

export interface SingleTrendChartProps {
  variant: 'single';
  title: string;
  data: PointsTrendDatum[];
  valueLabel: string;
  emptyMessage?: string;
}

export type PeriodTrendChartProps = ParticipantsTrendChartProps | SingleTrendChartProps;

export function PeriodTrendChart(props: PeriodTrendChartProps) {
  if (props.variant === 'single') {
    return <SingleTrendChart {...props} />;
  }
  return <ParticipantsTrendChart {...props} />;
}

function formatSigned(value: number): string {
  return value > 0 ? `+${value}` : String(value);
}

function SingleTrendChart({
  title,
  data,
  valueLabel,
  emptyMessage = 'No period data available for this window yet.',
}: SingleTrendChartProps) {
  const titleId = useId();
  const captionId = useId();
  const scrollRef = useRef<HTMLDivElement>(null);
  const newestKey = data.at(-1)?.periodKey;

  // On narrow screens the chart is wider than its scroller: start on the newest month.
  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (el && el.scrollWidth > el.clientWidth) {
      el.scrollLeft = el.scrollWidth - el.clientWidth;
    }
  }, [data.length, newestKey]);

  if (data.length === 0) {
    return <p className="text-sm text-text-muted">{emptyMessage}</p>;
  }

  // An even maximum of at least 2 keeps the three grid labels distinct whole numbers (0, half, max).
  const rawMax = Math.max(0, ...data.map((d) => Math.max(0, d.value)));
  const maxValue = 2 * Math.ceil(Math.max(2, rawMax) / 2);
  const slotWidth = 56;
  const padLeft = 40;
  const padRight = 16;
  const padTop = 16;
  const plotHeight = 140;
  const padBottom = 28;
  const svgWidth = Math.max(360, padLeft + padRight + data.length * slotWidth);
  const svgHeight = padTop + plotHeight + padBottom;
  const barWidth = Math.min(32, Math.max(16, Math.floor(slotWidth * 0.56)));

  const gridTicks = [0, 0.5, 1].map((fraction) => ({
    y: padTop + plotHeight - Math.round(plotHeight * fraction),
    value: Math.round(maxValue * fraction),
  }));

  return (
    <div>
      <div ref={scrollRef} tabIndex={0} role="region" aria-label={title} className="analytics-chart-scroll">
        <svg
          viewBox={`0 0 ${svgWidth} ${svgHeight}`}
          role="img"
          aria-labelledby={titleId}
          className="analytics-trend-svg"
        >
          <title id={titleId}>{title}</title>
          {gridTicks.map((tick) => (
            <g key={tick.y}>
              <line
                x1={padLeft}
                y1={tick.y}
                x2={svgWidth - padRight}
                y2={tick.y}
                className="analytics-grid-line"
              />
              <text x={padLeft - 6} y={tick.y + 4} textAnchor="end" className="analytics-axis-label">
                {tick.value}
              </text>
            </g>
          ))}

          {data.map((point, index) => {
            const centerX = padLeft + index * slotWidth + slotWidth / 2;
            const barX = Math.round(centerX - barWidth / 2);
            const height = Math.round((Math.max(0, point.value) / maxValue) * plotHeight);
            const label = `${point.periodKey}: ${point.value} ${valueLabel} (${point.eventsCount} events)`;
            return (
              <g key={point.periodKey} role="img" aria-label={label}>
                <title>{label}</title>
                {height > 0 ? (
                  <rect
                    x={barX}
                    y={padTop + plotHeight - height}
                    width={barWidth}
                    height={height}
                    rx="2"
                    className="analytics-bar-new"
                  />
                ) : null}
                {point.value < 0 ? (
                  // A month with a net deduction: a marker under the baseline and its signed value.
                  <g aria-hidden="true">
                    <rect
                      x={barX}
                      y={padTop + plotHeight + 1}
                      width={barWidth}
                      height={3}
                      rx="1"
                      className="analytics-bar-negative"
                    />
                    <text
                      x={centerX}
                      y={padTop + plotHeight - 6}
                      textAnchor="middle"
                      className="analytics-value-negative"
                    >
                      {point.value}
                    </text>
                  </g>
                ) : null}
                <text
                  x={centerX}
                  y={padTop + plotHeight + 18}
                  textAnchor="middle"
                  className="analytics-axis-label"
                  aria-hidden="true"
                >
                  {point.periodKey}
                </text>
              </g>
            );
          })}
        </svg>
      </div>

      <details className="mt-2">
        <summary className="analytics-details-summary">View accessible period breakdown table</summary>
        <div
          tabIndex={0}
          role="region"
          aria-labelledby={captionId}
          className="wave5-table-wrapper mt-2"
        >
          <table className="wave5-table wave5-table-stacked">
            <caption id={captionId} className="sr-only">
              {title} period data table
            </caption>
            <thead>
              <tr>
                <th scope="col">Month</th>
                <th scope="col">Events</th>
                <th scope="col">{valueLabel}</th>
              </tr>
            </thead>
            <tbody>
              {data.map((row) => (
                <tr key={row.periodKey}>
                  <th scope="row" className="tabular-nums">{row.periodKey}</th>
                  <td data-label="Events" className="tabular-nums">{row.eventsCount}</td>
                  <td data-label={valueLabel} className="tabular-nums">{formatSigned(row.value)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </details>
    </div>
  );
}

function ParticipantsTrendChart({
  title,
  data,
  primarySeriesLabel = 'New participants',
  secondarySeriesLabel = 'Returning participants',
  emptyMessage = 'No period data available for this window yet.',
}: ParticipantsTrendChartProps) {
  const titleId = useId();
  const captionId = useId();

  if (data.length === 0) {
    return (
      <p className="text-sm text-text-muted">{emptyMessage}</p>
    );
  }

  const maxTotal = Math.max(
    1,
    ...data.map((d) => Math.max(d.uniqueParticipants, d.newParticipants + d.returningParticipants)),
  );
  const slotWidth = 56;
  const padLeft = 40;
  const padRight = 16;
  const padTop = 16;
  const plotHeight = 140;
  const padBottom = 28;
  const svgWidth = Math.max(360, padLeft + padRight + data.length * slotWidth);
  const svgHeight = padTop + plotHeight + padBottom;
  const barWidth = Math.min(32, Math.max(16, Math.floor(slotWidth * 0.56)));

  const gridTicks = [0, 0.5, 1].map((fraction) => ({
    y: padTop + plotHeight - Math.round(plotHeight * fraction),
    value: Math.round(maxTotal * fraction),
  }));

  return (
    <div>
      <div className="analytics-legend" aria-label="Chart legend">
        <span className="analytics-legend-item">
          <span className="analytics-legend-swatch analytics-legend-swatch--new" aria-hidden="true" />
          <span>{primarySeriesLabel}</span>
        </span>
        <span className="analytics-legend-item">
          <span className="analytics-legend-swatch analytics-legend-swatch--returning" aria-hidden="true" />
          <span>{secondarySeriesLabel}</span>
        </span>
      </div>

      <div className="analytics-chart-scroll">
        <svg
          viewBox={`0 0 ${svgWidth} ${svgHeight}`}
          role="img"
          aria-labelledby={titleId}
          className="analytics-trend-svg"
        >
          <title id={titleId}>{title}</title>
          {gridTicks.map((tick) => (
            <g key={tick.y}>
              <line
                x1={padLeft}
                y1={tick.y}
                x2={svgWidth - padRight}
                y2={tick.y}
                className="analytics-grid-line"
              />
              <text
                x={padLeft - 6}
                y={tick.y + 4}
                textAnchor="end"
                className="analytics-axis-label"
              >
                {tick.value}
              </text>
            </g>
          ))}

          {data.map((point, index) => {
            const centerX = padLeft + index * slotWidth + slotWidth / 2;
            const barX = Math.round(centerX - barWidth / 2);
            const newHeight = Math.round((point.newParticipants / maxTotal) * plotHeight);
            const retHeight = Math.round((point.returningParticipants / maxTotal) * plotHeight);
            const newY = padTop + plotHeight - newHeight;
            const retY = Math.max(padTop, newY - retHeight);

            return (
              <g key={point.periodKey}>
                {newHeight > 0 ? (
                  <rect
                    x={barX}
                    y={newY}
                    width={barWidth}
                    height={newHeight}
                    rx="2"
                    className="analytics-bar-new"
                  >
                    <title>
                      {`${point.periodKey}: ${point.newParticipants} ${primarySeriesLabel.toLowerCase()}, ${point.returningParticipants} ${secondarySeriesLabel.toLowerCase()} (${point.eventsCount} events)`}
                    </title>
                  </rect>
                ) : null}
                {retHeight > 0 ? (
                  <rect
                    x={barX}
                    y={retY}
                    width={barWidth}
                    height={retHeight}
                    rx="2"
                    className="analytics-bar-returning"
                  >
                    <title>
                      {`${point.periodKey}: ${point.returningParticipants} ${secondarySeriesLabel.toLowerCase()}`}
                    </title>
                  </rect>
                ) : null}
                <text
                  x={centerX}
                  y={padTop + plotHeight + 18}
                  textAnchor="middle"
                  className="analytics-axis-label"
                >
                  {point.periodKey}
                </text>
              </g>
            );
          })}
        </svg>
      </div>

      <details className="mt-2">
        <summary className="analytics-details-summary">
          View accessible period breakdown table
        </summary>
        <div
          tabIndex={0}
          role="region"
          aria-labelledby={captionId}
          className="wave5-table-wrapper mt-2"
        >
          <table className="wave5-table wave5-table-stacked">
            <caption id={captionId} className="sr-only">
              {title} period data table
            </caption>
            <thead>
              <tr>
                <th scope="col">Period</th>
                <th scope="col">Events</th>
                <th scope="col">Participants</th>
                <th scope="col">{primarySeriesLabel}</th>
                <th scope="col">{secondarySeriesLabel}</th>
                <th scope="col">Talk hours</th>
              </tr>
            </thead>
            <tbody>
              {data.map((row) => (
                <tr key={row.periodKey}>
                  <th scope="row" className="tabular-nums">{row.periodKey}</th>
                  <td data-label="Events" className="tabular-nums">{row.eventsCount}</td>
                  <td data-label="Participants" className="tabular-nums">{row.uniqueParticipants}</td>
                  <td data-label={primarySeriesLabel} className="tabular-nums">{row.newParticipants}</td>
                  <td data-label={secondarySeriesLabel} className="tabular-nums">{row.returningParticipants}</td>
                  <td data-label="Talk hours" className="tabular-nums">
                    {(row.knowledgeSharingHours ?? 0).toFixed(1)}h
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </details>
    </div>
  );
}

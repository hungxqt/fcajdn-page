import { cn } from '../../lib/utils';

export interface ImpactMetricTileProps {
  label: string;
  value: string | number;
  subtitle?: string;
  badge?: string;
  tone?: 'default' | 'muted' | 'highlight';
  className?: string;
}

export function ImpactMetricTile({
  label,
  value,
  subtitle,
  badge,
  tone = 'default',
  className,
}: ImpactMetricTileProps) {
  return (
    <div
      className={cn(
        'analytics-metric-tile',
        tone === 'muted' && 'analytics-metric-tile--muted',
        tone === 'highlight' && 'analytics-metric-tile--highlight',
        className,
      )}
    >
      <div className="ui-flex ui-items-start ui-justify-between ui-gap-2">
        <span className="text-xs font-medium text-text-muted">{label}</span>
        {badge ? (
          <span className="analytics-meta-pill tabular-nums">{badge}</span>
        ) : null}
      </div>
      <div className="mt-2 font-mono text-2xl font-semibold tracking-tight text-text-strong tabular-nums">
        {value}
      </div>
      {subtitle ? (
        <div className="mt-1 text-xs text-text-muted tabular-nums">{subtitle}</div>
      ) : null}
    </div>
  );
}

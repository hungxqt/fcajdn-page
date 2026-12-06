export interface DistributionItem {
  label: string;
  count: number;
  secondaryText?: string;
}

export interface HorizontalDistributionListProps {
  items: DistributionItem[];
  emptyMessage?: string;
  valueSuffix?: string;
}

export function HorizontalDistributionList({
  items,
  emptyMessage = 'No items to display for this window.',
  valueSuffix = '',
}: HorizontalDistributionListProps) {
  if (items.length === 0) {
    return <p className="text-sm text-text-muted">{emptyMessage}</p>;
  }

  const maxCount = Math.max(1, ...items.map((item) => item.count));

  return (
    <ul className="analytics-dist-list">
      {items.map((item) => {
        const pct = item.count > 0 ? Math.max(4, Math.round((item.count / maxCount) * 100)) : 0;
        return (
          <li key={item.label} className="analytics-dist-row">
            <div className="analytics-dist-header">
              <span className="font-medium text-text-strong">{item.label}</span>
              <span className="font-mono text-xs text-text-muted tabular-nums">
                {item.count}{valueSuffix}
                {item.secondaryText ? ` · ${item.secondaryText}` : ''}
              </span>
            </div>
            <svg
              viewBox="0 0 100 8"
              preserveAspectRatio="none"
              aria-hidden="true"
              className="analytics-hbar-svg"
            >
              <rect x="0" y="0" width="100" height="8" rx="4" className="analytics-hbar-track" />
              {pct > 0 ? (
                <rect x="0" y="0" width={pct} height="8" rx="4" className="analytics-hbar-fill" />
              ) : null}
            </svg>
          </li>
        );
      })}
    </ul>
  );
}

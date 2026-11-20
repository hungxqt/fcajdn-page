interface KpiItem {
  label: string;
  value: number;
}

export function KpiStrip({ items }: { items: KpiItem[] }) {
  return (
    <dl className="m-0 grid grid-cols-2 overflow-hidden rounded-md border border-solid border-border-hairline bg-surface-base shadow-card">
      {items.map((item, index) => (
        <div
          key={item.label}
          className={index === 0 ? 'px-5 py-6 md:px-7' : 'border-0 border-l border-solid border-border-hairline px-5 py-6 md:px-7'}
        >
          <dt className="text-xs font-medium uppercase tracking-heading text-text-subtle">{item.label}</dt>
          <dd className="ui-m-0 ui-mt-2 font-mono text-2xl font-semibold tabular-nums text-text-strong sm:text-5xl">
            {item.value.toLocaleString('vi-VN')}
          </dd>
        </div>
      ))}
    </dl>
  );
}

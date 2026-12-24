import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, render, screen, within } from '@testing-library/react';
import { PeriodTrendChart } from './PeriodTrendChart';

describe('PeriodTrendChart single variant', () => {
  afterEach(() => cleanup());

  const data = [
    { periodKey: '2026-10', value: 60, eventsCount: 2 },
    { periodKey: '2026-11', value: -10, eventsCount: 0 },
    { periodKey: '2026-12', value: 0, eventsCount: 0 },
  ];

  it('draws one bar per positive month, no legend, and labels every month', () => {
    const { container } = render(
      <PeriodTrendChart variant="single" title="Points per month" data={data} valueLabel="points" />,
    );
    expect(screen.getByRole('img', { name: 'Points per month' })).toBeInTheDocument();
    expect(screen.queryByLabelText('Chart legend')).not.toBeInTheDocument();
    expect(screen.getByRole('img', { name: '2026-10: 60 points (2 events)' })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: '2026-11: -10 points (0 events)' })).toBeInTheDocument();
    // max(0, value): only the positive month has a bar; the negative month gets a marker.
    expect(container.querySelectorAll('rect.analytics-bar-new')).toHaveLength(1);
    expect(container.querySelectorAll('rect.analytics-bar-negative')).toHaveLength(1);
    expect(container.querySelector('text.analytics-value-negative')?.textContent).toBe('-10');
    expect(container.querySelectorAll('[style]')).toHaveLength(0);
  });

  it('makes the chart scroller focusable and starts it on the newest month', () => {
    const scrollWidth = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'scrollWidth');
    const clientWidth = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'clientWidth');
    Object.defineProperty(HTMLElement.prototype, 'scrollWidth', { configurable: true, get: () => 832 });
    Object.defineProperty(HTMLElement.prototype, 'clientWidth', { configurable: true, get: () => 343 });
    try {
      render(<PeriodTrendChart variant="single" title="Points per month" data={data} valueLabel="points" />);
      const scroller = screen.getByRole('region', { name: 'Points per month' });
      expect(scroller).toHaveAttribute('tabindex', '0');
      expect(scroller.scrollLeft).toBe(489);
    } finally {
      if (scrollWidth) Object.defineProperty(HTMLElement.prototype, 'scrollWidth', scrollWidth);
      if (clientWidth) Object.defineProperty(HTMLElement.prototype, 'clientWidth', clientWidth);
    }
  });

  it('lists signed values in a Month / Events / valueLabel table', () => {
    render(<PeriodTrendChart variant="single" title="Points per month" data={data} valueLabel="points" />);
    const table = screen.getByRole('table');
    const headers = within(table).getAllByRole('columnheader').map((th) => th.textContent);
    expect(headers).toEqual(['Month', 'Events', 'points']);
    const rows = within(table).getAllByRole('row').slice(1);
    expect(rows.map((row) => row.textContent)).toEqual(['2026-102+60', '2026-110-10', '2026-1200']);
  });

  it('shows the empty message without data', () => {
    render(
      <PeriodTrendChart variant="single" title="t" data={[]} valueLabel="points" emptyMessage="Nothing yet." />,
    );
    expect(screen.getByText('Nothing yet.')).toBeInTheDocument();
  });
});

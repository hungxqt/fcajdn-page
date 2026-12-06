import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, render, screen } from '@testing-library/react';
import { ImpactMetricTile } from '../ImpactMetricTile';
import { PeriodTrendChart } from '../PeriodTrendChart';
import { HorizontalDistributionList } from '../HorizontalDistributionList';

describe('CSP-safe analytics primitives', () => {
  afterEach(() => {
    cleanup();
  });

  it('renders ImpactMetricTile with badge and subtitle without inline styles', () => {
    const { container } = render(
      <ImpactMetricTile
        label="Unique participants"
        value={142}
        badge="41% repeat"
        subtitle="Confirmed attendees & speakers"
        tone="highlight"
      />,
    );
    expect(screen.getByText('Unique participants')).toBeTruthy();
    expect(screen.getByText('142')).toBeTruthy();
    expect(screen.getByText('41% repeat')).toBeTruthy();
    expect(container.querySelectorAll('[style]')).toHaveLength(0);
  });

  it('renders PeriodTrendChart SVG and accessible breakdown table without inline styles', () => {
    const { container } = render(
      <PeriodTrendChart
        title="Participation trend"
        data={[
          {
            periodKey: '2026-10',
            eventsCount: 2,
            uniqueParticipants: 40,
            newParticipants: 30,
            returningParticipants: 10,
            knowledgeSharingHours: 3.5,
          },
          {
            periodKey: '2026-11',
            eventsCount: 1,
            uniqueParticipants: 25,
            newParticipants: 10,
            returningParticipants: 15,
            knowledgeSharingHours: 2,
          },
        ]}
      />,
    );

    expect(screen.getByRole('img', { name: 'Participation trend' })).toBeTruthy();
    expect(screen.getByText('View accessible period breakdown table')).toBeTruthy();
    expect(screen.getAllByText('2026-10').length).toBeGreaterThan(0);
    expect(screen.getAllByText('2026-11').length).toBeGreaterThan(0);
    expect(container.querySelectorAll('style')).toHaveLength(0);
    expect(container.querySelectorAll('[style]')).toHaveLength(0);
  });

  it('renders HorizontalDistributionList SVG bars without inline style widths', () => {
    const { container } = render(
      <HorizontalDistributionList
        items={[
          { label: '#rust', count: 6, secondaryText: '120 participants' },
          { label: '#pg17', count: 3, secondaryText: '60 participants' },
        ]}
        valueSuffix=" events"
      />,
    );

    expect(screen.getByText('#rust')).toBeTruthy();
    expect(screen.getByText('6 events · 120 participants')).toBeTruthy();
    expect(container.querySelectorAll('svg rect')).toHaveLength(4);
    expect(container.querySelectorAll('[style]')).toHaveLength(0);
  });
});

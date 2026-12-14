import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { BadgeItemView } from '@/types/api';
import { BadgeSheetRenderer } from './BadgeSheetRenderer';

function makeBadges(count: number): BadgeItemView[] {
  return Array.from({ length: count }, (_, idx) => ({
    user_id: `user-${idx + 1}`,
    participation_id: idx === 0 ? null : `part-${idx + 1}`,
    display_name: idx === 0 ? 'Staff Coordinator' : `Guest ${idx + 1}`,
    role: idx === 0 ? 'staff' : idx === 1 ? 'speaker' : 'attendee',
    role_label: idx === 0 ? 'Staff' : idx === 1 ? 'Speaker' : 'Attendee',
    secondary_role: idx === 1 ? 'attendee' : null,
    secondary_role_label: idx === 1 ? 'Attendee' : null,
    company_name: 'AWS User Group',
    job_title: idx === 1 ? 'Principal Engineer' : null,
    affiliation: idx === 1 ? 'Principal Engineer · AWS User Group' : 'AWS User Group',
    ticket_id: idx === 0 ? null : `1111222233334444550${idx}`,
    qr_payload: idx === 0 ? null : `EH1:1111222233334444550${idx}`,
    checked_in: idx === 1,
    checked_in_at: idx === 1 ? '2026-12-05T08:00:00Z' : null,
  }));
}

describe('BadgeSheetRenderer', () => {
  afterEach(() => {
    cleanup();
  });

  it('paginates badges cleanly across A4 8-up, Letter 4-up, and Thermal layouts without inline styles', () => {
    const badges = makeBadges(10);

    const { container, rerender } = render(
      <BadgeSheetRenderer badges={badges} eventTitle="Da Nang Cloud Day" layout="a4_8up" />,
    );

    expect(screen.getByTestId('badge-sheet-renderer')).toHaveAttribute('data-badge-layout', 'a4_8up');
    expect(screen.getAllByTestId('badge-sheet-page')).toHaveLength(2);
    expect(screen.getAllByTestId('badge-card')).toHaveLength(10);
    // Strict CSP: zero inline `style` attributes anywhere in rendered tree.
    expect(container.querySelectorAll('[style]')).toHaveLength(0);

    // Dual-role badge displays primary + secondary pill; staff-only renders without QR.
    expect(screen.getByText('Speaker')).toBeInTheDocument();
    expect(screen.getByText('Attendee', { selector: '.badge-secondary-pill' })).toBeInTheDocument();
    expect(screen.getByText('Event Staff')).toBeInTheDocument();

    rerender(
      <BadgeSheetRenderer
        badges={badges}
        eventTitle="Da Nang Cloud Day"
        layout="letter_4up"
        showSecondaryRole={false}
      />,
    );
    expect(screen.getByTestId('badge-sheet-renderer')).toHaveAttribute('data-badge-layout', 'letter_4up');
    expect(screen.getAllByTestId('badge-sheet-page')).toHaveLength(3);
    expect(screen.queryByText('Attendee', { selector: '.badge-secondary-pill' })).not.toBeInTheDocument();

    rerender(
      <BadgeSheetRenderer
        badges={badges.slice(0, 3)}
        eventTitle="Da Nang Cloud Day"
        layout="thermal_100x62"
      />,
    );
    expect(screen.getAllByTestId('badge-sheet-page')).toHaveLength(3);
    expect(container.querySelectorAll('[style]')).toHaveLength(0);
  });
});

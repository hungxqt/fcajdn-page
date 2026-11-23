import { render, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import type { ListResponse, RegistrationView } from '../../types/api';
import { RegistrationsTab } from './RegistrationsTab';

function registration(id: string, closedReason: RegistrationView['closed_reason']): RegistrationView {
  return {
    id,
    status: 'cancelled',
    effective_status: 'cancelled',
    applied_at: '2026-11-19T00:00:00Z',
    registered_at: null,
    cancelled_at: '2026-11-20T00:00:00Z',
    can_cancel_until: null,
    checked_in_at: null,
    closed_reason: closedReason,
    application: null,
    event: {
      id: `event-${id}`,
      title: `Event ${id}`,
      status: 'published',
      starts_at: '2099-12-01T02:00:00Z',
      ends_at: '2099-12-01T06:00:00Z',
    },
  };
}

function renderTab(row: RegistrationView) {
  const regs = { data: [row], meta: { page: 1, page_size: 20, total: 1, total_pages: 1 } } as unknown as ListResponse<RegistrationView>;
  render(
    <MemoryRouter>
      <RegistrationsTab
        regs={regs} regsLoading={false} regsError={null} regSuccess={null} regStatus="all" regTime=""
        regSort="upcoming_first" hasRegFilter={false} nowMs={Date.parse('2026-11-23T00:00:00Z')}
        downloadingIcsRowIds={new Set()} onStatusChange={vi.fn()} onTimeChange={vi.fn()} onSortChange={vi.fn()}
        onResetFilters={vi.fn()} onPageChange={vi.fn()} onRequestCancel={vi.fn()} onDownloadRowIcs={vi.fn()}
      />
    </MemoryRouter>,
  );
  return within(document.querySelector('[data-slot="registration-card"]') as HTMLElement);
}

describe('RegistrationsTab closed rows', () => {
  it('shows a converted row as a speaker conversion without Apply again', () => {
    const card = renderTab(registration('a', 'converted_to_speaker'));
    expect(card.getByText('Converted to speaker')).toBeTruthy();
    expect(card.queryByText('Canceled')).toBeNull();
    expect(card.queryByText('Apply again')).toBeNull();
    expect(card.getByText(/You are a speaker at this event\. Your speaker ticket is under/)).toBeTruthy();
    expect(card.getByRole('link', { name: 'My proposals' }).getAttribute('href')).toBe('/me/participations?tab=submissions');
  });

  it('keeps Canceled and Apply again for a withdrawn row', () => {
    const card = renderTab(registration('b', 'withdrawn'));
    expect(card.getByText('Canceled')).toBeTruthy();
    expect(card.getByText('Apply again')).toBeTruthy();
    expect(card.queryByText('Converted to speaker')).toBeNull();
  });
});

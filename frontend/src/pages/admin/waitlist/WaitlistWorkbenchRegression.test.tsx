import '@testing-library/jest-dom/vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { AdminWaitlistPage } from '../AdminWaitlistPage';

function json(data: unknown, status = 200) {
  return new Response(JSON.stringify(data), { status, headers: { 'Content-Type': 'application/json' } });
}

function row(id: string, eventId: string, position: number) {
  return {
    id,
    event_id: eventId,
    event_title: `Event ${eventId}`,
    event_starts_at: '2099-12-01T09:00:00Z',
    event_status: 'published',
    event_capacity: 100,
    event_registered_count: 50,
    seats_remaining: 50,
    active_pending_count: 0,
    user: { id: `u-${id}`, name: `User ${id}`, email: `${id}@example.com`, status: 'active' },
    status: 'waitlisted',
    effective_status: 'waitlisted',
    reason: 'Muốn tham dự sự kiện.',
    source_type: 'direct',
    source_speaker_submission_id: null,
    waitlisted_at: '2026-11-20T09:00:00Z',
    fifo_position: position,
    is_eligible_for_auto_promote: true,
    can_promote_fifo: true,
    can_promote_with_override: false,
  };
}

const rows = [row('w1', 'e1', 1), row('w2', 'e1', 2), row('w3', 'e2', 1)];

function setMedia(matches: boolean) {
  Object.defineProperty(window, 'matchMedia', {
    configurable: true,
    value: vi.fn().mockReturnValue({ matches, addEventListener: vi.fn(), removeEventListener: vi.fn() }),
  });
}

function renderPage() {
  return render(<MemoryRouter initialEntries={['/admin/waitlist']}><Routes><Route path="/admin/waitlist" element={<AdminWaitlistPage />} /></Routes></MemoryRouter>);
}

afterEach(() => vi.restoreAllMocks());

describe('waitlist workbench regressions', () => {
  it('reloads the current filter after a row promotion', async () => {
    setMedia(false);
    const gets: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      if (init?.method === 'POST') return json({ id: 'w1' });
      gets.push(url);
      return json({ data: rows, meta: { page: 1, page_size: 20, total_items: 3, total_pages: 1 } });
    });
    renderPage();
    await screen.findByText('User w1');
    fireEvent.change(screen.getByLabelText('Vòng đời sự kiện'), { target: { value: 'expired' } });
    await waitFor(() => expect(gets.some((url) => url.includes('lifecycle=expired'))).toBe(true));
    fireEvent.click(screen.getAllByRole('button', { name: 'Chuyển sang chờ duyệt' })[0]);
    await waitFor(() => expect(gets.at(-1)).toContain('lifecycle=expired'));
  });

  it('clears controlled selection, re-enables other events, and hides inapplicable select-all', async () => {
    setMedia(false);
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(json({ data: rows, meta: { page: 1, page_size: 20, total_items: 3, total_pages: 1 } }));
    renderPage();
    const first = await screen.findByLabelText('Chọn cấp suất bổ sung cho User w1');
    fireEvent.click(first);
    expect(screen.getByLabelText('Chọn cấp suất bổ sung cho User w3')).toBeDisabled();
    fireEvent.click(screen.getByRole('button', { name: 'Bỏ chọn' }));
    expect(screen.getByLabelText('Chọn cấp suất bổ sung cho User w1')).not.toBeChecked();
    expect(screen.getByLabelText('Chọn cấp suất bổ sung cho User w3')).not.toBeDisabled();
    expect(screen.queryByRole('checkbox', { name: /Chọn tất cả ứng viên hợp lệ trên trang/ })).not.toBeInTheDocument();
  });

  it('shows select-all for one event and toggles every eligible row', async () => {
    setMedia(false);
    const oneEventRows = rows.filter((item) => item.event_id === 'e1');
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(json({ data: oneEventRows, meta: { page: 1, page_size: 20, total_items: 2, total_pages: 1 } }));
    renderPage();
    const selectAll = await screen.findByRole('checkbox', { name: /Chọn tất cả ứng viên hợp lệ trên trang/ });
    fireEvent.click(selectAll);
    expect(screen.getByLabelText('Chọn cấp suất bổ sung cho User w1')).toBeChecked();
    expect(screen.getByLabelText('Chọn cấp suất bổ sung cho User w2')).toBeChecked();
    fireEvent.click(screen.getByRole('checkbox', { name: /Chọn tất cả ứng viên hợp lệ trên trang/ }));
    expect(screen.getByLabelText('Chọn cấp suất bổ sung cho User w1')).not.toBeChecked();
  });

  it('allows selecting a waitlist card on mobile', async () => {
    setMedia(true);
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(json({ data: rows, meta: { page: 1, page_size: 20, total_items: 3, total_pages: 1 } }));
    renderPage();
    const checkbox = await screen.findByLabelText('Chọn cấp suất bổ sung cho User w1');
    fireEvent.click(checkbox);
    expect(screen.getByText('Đã chọn 1 hồ sơ')).toBeInTheDocument();
  });
});

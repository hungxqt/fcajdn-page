import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { BatchReviewModal } from './BatchReviewModal';

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('BatchReviewModal (Wave 3 Finding 20 / API-111)', () => {
  it('renders capacity progress preview, warns when over capacity, and submits batch approve', async () => {
    const onSuccess = vi.fn();
    const onClose = vi.fn();
    let capturedBody: Record<string, unknown> | null = null;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.includes('/api/v1/admin/events/evt-1/registrations/batch-review')) {
        capturedBody = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
        return new Response(
          JSON.stringify({
            event_id: 'evt-1',
            decision: 'approve',
            processed_count: 3,
            approved_count: 3,
            rejected_count: 0,
            already_target_count: 0,
            waitlist_promoted_count: 0,
            items: [],
          }),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const { rerender } = render(
      <BatchReviewModal
        open
        decision="approve"
        eventId="evt-1"
        eventTitle="Rust Systems Workshop"
        registrationIds={['reg-1', 'reg-2', 'reg-3']}
        generalSelectedCount={2}
        extraSlotSelectedCount={1}
        capacity={10}
        generalRegisteredCount={9}
        onClose={onClose}
        onSuccess={onSuccess}
      />,
    );

    expect(
      screen.getByRole('progressbar', { name: 'Dự báo sức chứa sau khi duyệt hàng loạt' }),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/Nhóm đã chọn cần 2 chỗ chung nhưng chỉ còn 1 chỗ trống/i),
    ).toBeInTheDocument();

    rerender(
      <BatchReviewModal
        open
        decision="approve"
        eventId="evt-1"
        eventTitle="Rust Systems Workshop"
        registrationIds={['reg-1', 'reg-2', 'reg-3']}
        generalSelectedCount={2}
        extraSlotSelectedCount={1}
        capacity={10}
        generalRegisteredCount={7}
        onClose={onClose}
        onSuccess={onSuccess}
      />,
    );

    expect(
      screen.queryByText(/Nhóm đã chọn cần 2 chỗ chung nhưng chỉ còn/i),
    ).not.toBeInTheDocument();

    fireEvent.change(screen.getByLabelText(/Ghi chú duyệt/i), {
      target: { value: 'Chào mừng các bạn tham dự!' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Xác nhận duyệt 3 đơn/i }));

    await waitFor(() => {
      expect(onSuccess).toHaveBeenCalledTimes(1);
    });
    expect(capturedBody).toEqual({
      decision: 'approve',
      registration_ids: ['reg-1', 'reg-2', 'reg-3'],
      review_note: 'Chào mừng các bạn tham dự!',
    });
  });

  it('requires review_note for batch reject and calls onConflictRefresh on 409 conflict', async () => {
    const onSuccess = vi.fn();
    const onConflictRefresh = vi.fn();

    vi.spyOn(globalThis, 'fetch').mockImplementation(async () => {
      return new Response(
        JSON.stringify({
          error: 'invalid_state_transition',
          description: 'At least one registration in the batch cannot transition from its current status',
          errors: {
            to: 'rejected',
            conflicting_registrations: [{ registration_id: 'reg-2', status: 'registered' }],
          },
        }),
        { status: 409, headers: { 'Content-Type': 'application/json' } },
      );
    });

    render(
      <BatchReviewModal
        open
        decision="reject"
        eventId="evt-1"
        eventTitle="Rust Systems Workshop"
        registrationIds={['reg-1', 'reg-2']}
        onClose={vi.fn()}
        onSuccess={onSuccess}
        onConflictRefresh={onConflictRefresh}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: /Xác nhận từ chối 2 đơn/i }));

    expect(
      await screen.findByText('Vui lòng nhập lý do từ chối chung (từ 1 đến 1000 ký tự).'),
    ).toBeInTheDocument();
    expect(onSuccess).not.toHaveBeenCalled();

    fireEvent.change(screen.getByLabelText(/Lý do từ chối chung/i), {
      target: { value: 'Hồ sơ chưa phù hợp với tiêu chí chuyên môn của sự kiện.' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Xác nhận từ chối 2 đơn/i }));

    await waitFor(() => {
      expect(onConflictRefresh).toHaveBeenCalledTimes(1);
    });
    expect(
      await screen.findByText(/1 đơn trong danh sách không còn ở trạng thái phù hợp cho thao tác hàng loạt/i),
    ).toBeInTheDocument();
  });
});

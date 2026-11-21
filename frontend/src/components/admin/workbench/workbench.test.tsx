import '@testing-library/jest-dom/vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ApprovalSplitWorkbench } from './ApprovalSplitWorkbench';
import { OutboxConfirmDialog } from './OutboxConfirmDialog';

describe('admin approval workbench', () => {
  beforeEach(() => window.localStorage.clear());

  it('runs enabled shortcuts but ignores text inputs', () => {
    const approve = vi.fn();
    const next = vi.fn();
    render(
      <ApprovalSplitWorkbench
        hasSelection
        inspector={<div>Hồ sơ</div>}
        inspectorOpen={false}
        onInspectorOpenChange={() => undefined}
        shortcuts={{ approve, next }}
        list={<div><input aria-label="Ghi chú" /><button type="button">Hàng đang chọn</button></div>}
      />,
    );
    const row = screen.getByRole('button', { name: 'Hàng đang chọn' });
    row.focus();
    fireEvent.keyDown(row, { key: 'a' });
    fireEvent.keyDown(row, { key: 'j' });
    expect(approve).toHaveBeenCalledOnce();
    expect(next).toHaveBeenCalledOnce();

    const input = screen.getByRole('textbox', { name: 'Ghi chú' });
    input.focus();
    fireEvent.keyDown(input, { key: 'a' });
    expect(approve).toHaveBeenCalledOnce();

    document.body.focus();
    fireEvent.keyDown(document, { key: 'a' });
    expect(approve).toHaveBeenCalledTimes(2);
  });

  it('lets administrators disable single-key shortcuts', () => {
    const approve = vi.fn();
    render(<ApprovalSplitWorkbench hasSelection inspector={<div />} inspectorOpen={false} onInspectorOpenChange={() => undefined} shortcuts={{ approve }} list={<button type="button">Hàng đang chọn</button>} />);
    fireEvent.click(screen.getByRole('button', { name: 'Phím tắt' }));
    fireEvent.click(screen.getByRole('button', { name: 'Tắt phím tắt' }));
    fireEvent.click(screen.getByRole('button', { name: 'Đóng hướng dẫn' }));
    const row = screen.getByRole('button', { name: 'Hàng đang chọn' });
    row.focus();
    fireEvent.keyDown(row, { key: 'a' });
    expect(approve).not.toHaveBeenCalled();
    expect(window.localStorage.getItem('fcaj:admin-shortcuts-enabled')).toBe('false');
  });

  it('moves focus into the mobile drawer when it opens', async () => {
    const { rerender } = render(<ApprovalSplitWorkbench hasSelection inspector={<div>Hồ sơ</div>} inspectorOpen={false} onInspectorOpenChange={() => undefined} shortcuts={{}} list={<button type="button">Hàng</button>} />);
    rerender(<ApprovalSplitWorkbench hasSelection inspector={<div>Hồ sơ</div>} inspectorOpen onInspectorOpenChange={() => undefined} shortcuts={{}} list={<button type="button">Hàng</button>} />);
    await waitFor(() => expect(screen.getByRole('button', { name: 'Đóng' })).toHaveFocus());
  });

  it('shows recipient count, active filter, preview, and explicit final action', () => {
    render(<OutboxConfirmDialog open action="cấp suất bổ sung" recipientCount={2} activeFilter="Sự kiện: Rust Conf" recipients={['An', 'Bình']} preview="Mẫu thông báo" finalLabel="Xác nhận cấp suất bổ sung" onClose={() => undefined} onConfirm={() => undefined} />);
    expect(screen.getByText('2')).toBeInTheDocument();
    expect(screen.getByText('Sự kiện: Rust Conf')).toBeInTheDocument();
    expect(screen.getByText('Mẫu thông báo')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Xác nhận cấp suất bổ sung' })).toBeInTheDocument();
  });
});

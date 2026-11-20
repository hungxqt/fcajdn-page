import { fireEvent, render, screen } from '@testing-library/react';
import { createRef } from 'react';
import { vi } from 'vitest';
import { Alert } from './Alert';
import { Button } from './Button';
import { Card } from './Card';
import { Checkbox } from './Checkbox';
import { SelectField, TextInput } from './FormFields';
import { Label } from './Label';
import { StatusBadge, resolveStatusBadgeState } from './status-badge';
import { Toggle } from './Toggle';

describe('FCAJ UI primitives', () => {
  it('keeps focus and guards activation while loading', () => {
    const onClick = vi.fn();
    const { rerender } = render(<Button onClick={onClick}>Lưu thay đổi</Button>);
    const button = screen.getByRole('button', { name: 'Lưu thay đổi' });
    button.focus();

    rerender(
      <Button loading onClick={onClick}>
        Lưu thay đổi
      </Button>,
    );
    const loadingButton = screen.getByRole('button', { name: /Đang xử lý/ });
    expect(loadingButton).not.toBeDisabled();
    expect(loadingButton).toHaveAttribute('aria-disabled', 'true');
    expect(loadingButton).toHaveAttribute('aria-busy', 'true');
    expect(loadingButton).toHaveFocus();
    fireEvent.click(loadingButton);
    expect(onClick).not.toHaveBeenCalled();
  });

  it('passes ref and native props through the asChild slot', () => {
    const ref = createRef<HTMLButtonElement>();
    render(
      <Button asChild ref={ref} title="Mở sự kiện">
        <a href="/events">Mở</a>
      </Button>,
    );
    const link = screen.getByRole('link', { name: 'Mở' });
    expect(link).toHaveAttribute('href', '/events');
    expect(link).toHaveAttribute('title', 'Mở sự kiện');
    expect(ref.current).toBe(link);
  });

  it('renders token card and outline destructive button variants', () => {
    render(
      <Card compact>
        <Button variant="destructive">Xóa</Button>
      </Card>,
    );
    expect(screen.getByText('Xóa').parentElement).toHaveClass('rounded-md', 'shadow-card', 'px-5');
    expect(screen.getByRole('button', { name: 'Xóa' })).toHaveClass(
      'bg-surface-base',
      'text-status-error-text',
      'border-status-error-ring',
    );
  });

  it('links field errors and hints to native form controls', () => {
    render(
      <>
        <TextInput id="email" label="Email" error="Email không hợp lệ" />
        <SelectField id="role" label="Vai trò" hint="Chọn một vai trò">
          <option value="attendee">Người tham dự</option>
        </SelectField>
      </>,
    );

    expect(screen.getByLabelText('Email')).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByLabelText('Email')).toHaveAttribute('aria-describedby', 'email-error');
    expect(screen.getByRole('alert')).toHaveTextContent('Email không hợp lệ');
    expect(screen.getByLabelText('Vai trò')).toHaveAttribute('aria-describedby', 'role-hint');
  });

  it('uses the standalone Radix checkbox with a visible label', () => {
    const onCheckedChange = vi.fn();
    render(
      <div>
        <Checkbox id="consent" checked={false} onCheckedChange={onCheckedChange} />
        <Label htmlFor="consent">Đồng ý nhận email</Label>
      </div>,
    );

    fireEvent.click(screen.getByRole('checkbox', { name: 'Đồng ý nhận email' }));
    expect(onCheckedChange).toHaveBeenCalledWith(true);
  });

  it('gives pressed toggles their own state instead of Button styling', () => {
    render(<Toggle pressed>Tháng</Toggle>);
    expect(screen.getByRole('button', { name: 'Tháng' })).toHaveAttribute('data-state', 'on');
    expect(screen.getByRole('button', { name: 'Tháng' })).toHaveClass(
      'data-[state=on]:bg-action-primary',
      'data-[state=on]:text-text-inverse',
    );
  });

  it('maps backend statuses and only honors the exact expired override', () => {
    expect(resolveStatusBadgeState({ status: 'registered' })).toBe('approved');
    expect(resolveStatusBadgeState({ status: 'waitlisted' })).toBe('waitlist');
    expect(resolveStatusBadgeState({ status: 'registered', effectiveStatus: 'expired' })).toBe('past');
    expect(resolveStatusBadgeState({ status: 'registered', effectiveStatus: 'event_completed' })).toBe(
      'approved',
    );

    render(<StatusBadge status="revision_requested" />);
    const badge = screen.getByText('Cần chỉnh sửa');
    expect(badge).toHaveAttribute('data-state', 'pending');
    expect(badge).toHaveClass('border-dashed');
  });

  it('reserves red treatment for destructive alerts', () => {
    const { rerender } = render(<Alert tone="info">Thông tin</Alert>);
    expect(screen.getByRole('status')).toHaveClass('text-text-muted');
    expect(screen.getByRole('status')).not.toHaveClass('text-status-error-text');

    rerender(<Alert tone="destructive">Có lỗi</Alert>);
    expect(screen.getByRole('alert')).toHaveClass(
      'bg-status-error-surface',
      'text-status-error-text',
    );
  });
});

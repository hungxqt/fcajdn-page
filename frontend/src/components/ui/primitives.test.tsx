import { fireEvent, render, screen } from '@testing-library/react';
import { vi } from 'vitest';
import { Alert } from './Alert';
import { Button } from './Button';
import { Card } from './Card';
import { CheckboxField, SelectField, TextInput } from './FormFields';
import { StatusBadge, resolveStatusBadgeState } from './status-badge';

 describe('FCAJ UI primitives', () => {
  it('keeps button behavior while exposing loading state accessibly', () => {
    const onClick = vi.fn();
    const { rerender } = render(<Button onClick={onClick}>Lưu thay đổi</Button>);

    fireEvent.click(screen.getByRole('button', { name: 'Lưu thay đổi' }));
    expect(onClick).toHaveBeenCalledOnce();

    rerender(
      <Button loading onClick={onClick}>
        Lưu thay đổi
      </Button>,
    );
    const loadingButton = screen.getByRole('button', { name: /Đang xử lý/ });
    expect(loadingButton).toBeDisabled();
    expect(loadingButton).toHaveAttribute('aria-busy', 'true');
    expect(loadingButton).toHaveClass('rounded-lg', 'focus-visible:shadow-focus');
  });

  it('renders a six-pixel token card without legacy card classes', () => {
    render(<Card compact>Nội dung</Card>);
    expect(screen.getByText('Nội dung')).toHaveClass('rounded-md', 'shadow-card', 'px-5!');
    expect(screen.getByText('Nội dung')).not.toHaveClass('card', 'card-compact');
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

  it('uses the Radix checkbox with an associated visible label', () => {
    const onCheckedChange = vi.fn();
    render(
      <CheckboxField
        id="consent"
        label="Đồng ý nhận email"
        checked={false}
        onCheckedChange={onCheckedChange}
      />,
    );

    fireEvent.click(screen.getByRole('checkbox', { name: 'Đồng ý nhận email' }));
    expect(onCheckedChange).toHaveBeenCalledWith(true);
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

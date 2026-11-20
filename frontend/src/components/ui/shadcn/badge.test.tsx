import { render, screen } from '@testing-library/react';

import { Badge } from './badge';

describe('Badge', () => {
  it('renders with FCAJ token-mapped Tailwind classes', () => {
    render(<Badge>Chờ duyệt</Badge>);

    const badge = screen.getByText('Chờ duyệt');
    expect(badge).toHaveAttribute('data-slot', 'badge');
    expect(badge).toHaveClass(
      'rounded-lg',
      'bg-surface-muted',
      'text-text-default',
      'duration-instant',
    );
  });

  it('uses error tokens for the destructive variant', () => {
    render(<Badge variant="destructive">Từ chối</Badge>);

    expect(screen.getByText('Từ chối')).toHaveClass(
      'border-status-error-ring',
      'bg-status-error-surface',
      'text-status-error-text',
    );
  });
});

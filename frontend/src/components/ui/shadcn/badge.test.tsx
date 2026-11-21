import { render, screen } from '@testing-library/react';

import { Badge } from './badge';

describe('Badge', () => {
  it('renders with FCAJ token-mapped Tailwind classes', () => {
    render(<Badge>Pending review</Badge>);

    const badge = screen.getByText('Pending review');
    expect(badge).toHaveAttribute('data-slot', 'badge');
    expect(badge).toHaveClass(
      'rounded-lg',
      'bg-surface-muted',
      'text-text-default',
      'duration-instant',
    );
  });

  it('uses error tokens for the destructive variant', () => {
    render(<Badge variant="destructive">Rejected</Badge>);

    expect(screen.getByText('Rejected')).toHaveClass(
      'border-status-error-ring',
      'bg-status-error-surface',
      'text-status-error-text',
    );
  });
});

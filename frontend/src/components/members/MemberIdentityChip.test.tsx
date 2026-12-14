import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { MemberIdentityChip } from './MemberIdentityChip';

describe('MemberIdentityChip', () => {
  afterEach(() => {
    cleanup();
  });

  it('links to public member profile and falls back to initials when avatar url is unsafe or errors', () => {
    const { container } = render(
      <MemoryRouter>
        <MemberIdentityChip
          memberId="00000000-0000-0000-0000-000000000101"
          name="Minh Builder"
          avatarUrl="https://evil.example/avatar.png"
          subtitle="Serverless Lead"
          badgeLabel="Speaker"
        />
      </MemoryRouter>,
    );

    const link = screen.getByRole('link', { name: /Minh Builder/i });
    expect(link).toHaveAttribute('href', '/members/00000000-0000-0000-0000-000000000101');
    expect(screen.getByText('Serverless Lead')).toBeInTheDocument();
    expect(screen.getByText('Speaker')).toBeInTheDocument();
    expect(container.querySelector('img')).toBeNull();
    expect(screen.getByText('MB')).toBeInTheDocument();
  });

  it('renders safe same-origin member avatar and falls back cleanly on image error', () => {
    const safeUrl =
      '/api/v1/members/11111111-1111-1111-1111-111111111111/avatar/22222222-2222-2222-2222-222222222222';
    const { container } = render(
      <MemoryRouter>
        <MemberIdentityChip
          memberId="11111111-1111-1111-1111-111111111111"
          name="Lan Architect"
          avatarUrl={safeUrl}
          linkToProfile={false}
        />
      </MemoryRouter>,
    );

    expect(screen.queryByRole('link')).toBeNull();
    const img = container.querySelector('img');
    expect(img).not.toBeNull();
    expect(img).toHaveAttribute('src', safeUrl);

    fireEvent.error(img!);
    expect(container.querySelector('img')).toBeNull();
    expect(screen.getByText('LA')).toBeInTheDocument();
  });
});

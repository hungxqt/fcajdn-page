import { createRef, type ReactElement } from 'react';
import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { MemberAvatar } from './MemberAvatar';
import { MemberProfileHeader } from './MemberProfileHeader';
import { memberProfile } from './memberProfile.fixtures';

function renderHeader(ui: ReactElement) {
  return render(<MemoryRouter>{ui}</MemoryRouter>);
}

describe('MemberProfileHeader', () => {
  afterEach(() => cleanup());

  it('keeps the default output: About, tags, summary, a plain h1 and the lg avatar', () => {
    const { container } = renderHeader(<MemberProfileHeader profile={memberProfile()} />);

    const heading = screen.getByRole('heading', { level: 1, name: 'Minh Builder' });
    expect(heading).not.toHaveAttribute('tabindex');
    expect(heading).not.toHaveAttribute('data-page-heading');
    expect(screen.getByRole('heading', { level: 2, name: 'About' })).toBeInTheDocument();
    expect(screen.getByText('Interests:')).toBeInTheDocument();
    expect(screen.getByText('Expertise:')).toBeInTheDocument();
    expect(screen.getByText('Events attended')).toBeInTheDocument();
    const avatar = container.querySelector('.member-avatar');
    expect(avatar).toHaveClass('member-avatar--lg');
    expect(avatar).not.toHaveClass('member-avatar--honor');
    expect(screen.getByRole('button', { name: 'Copy profile link' })).toBeInTheDocument();
  });

  it('compact hides About, tags and summary, and renders meta, aside, honor ring and a focusable heading', () => {
    const headingRef = createRef<HTMLHeadingElement>();
    const { container } = renderHeader(
      <MemberProfileHeader
        profile={memberProfile()}
        compact
        avatarSize="xl"
        honorRank={2}
        meta={<p>All-time rank 2 of 34</p>}
        aside={<p>140 total points</p>}
        headingRef={headingRef}
      />,
    );

    const heading = screen.getByRole('heading', { level: 1, name: 'Minh Builder' });
    expect(headingRef.current).toBe(heading);
    expect(heading).toHaveAttribute('tabindex', '-1');
    expect(heading).toHaveAttribute('data-page-heading');
    expect(screen.queryByRole('heading', { name: 'About' })).not.toBeInTheDocument();
    expect(screen.queryByText('Interests:')).not.toBeInTheDocument();
    expect(screen.queryByText('Events attended')).not.toBeInTheDocument();
    expect(screen.getByText('All-time rank 2 of 34')).toBeInTheDocument();
    expect(screen.getByText('140 total points')).toBeInTheDocument();
    const avatar = container.querySelector('.member-avatar');
    expect(avatar).toHaveClass('member-avatar--xl', 'member-avatar--honor', 'member-avatar--honor-2');
  });
});

describe('MemberAvatar', () => {
  afterEach(() => cleanup());

  it('adds the honor ring only for ranks 1-3', () => {
    const { container } = render(
      <div>
        <MemberAvatar name="A B" honorRank={1} size="xl" />
        <MemberAvatar name="C D" honorRank={4} />
        <MemberAvatar name="E F" honorRank={null} />
      </div>,
    );
    const avatars = within(container).getAllByText(/^[A-Z]{2}$/).map((el) => el.parentElement);
    expect(avatars[0]).toHaveClass('member-avatar--xl', 'member-avatar--honor-1');
    expect(avatars[1]).not.toHaveClass('member-avatar--honor');
    expect(avatars[2]).not.toHaveClass('member-avatar--honor');
  });
});

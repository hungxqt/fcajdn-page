import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { RegistrationApplicationModal } from './RegistrationApplicationModal';
import type { UserView } from '@/types/api';

const attendeeUser: UserView = {
  id: 'u-reg-1',
  email: 'attendee@example.com',
  name: 'Nguyen Van A',
  role: 'user',
  status: 'active',
  email_verified: true,
  created_at: '2026-11-01T00:00:00Z',
  email_ownership: { status: 'unproven', verified_at: null },
  verification: { status: 'verified', method: 'admin_manual', verified_at: '2026-11-01T00:00:00Z' },
  avatar_version: '0',
  avatar: null,
  pending_email_change: null,
  has_password: true,
  mfa_enabled: false,
  mfa_enabled_at: null,
  headline: null,
  default_speaker_bio: null,
  github_url: null,
  linkedin_url: null,
  website_url: null,
  profile: {
    occupation_status: null,
    school_name: null,
    cloud_experience_band: null,
    job_title: null,
    company_name: null,
    linkedin_url: null,
    facebook_url: null,
    complete: false,
    missing_fields: [],
  },
};

describe('RegistrationApplicationModal', () => {
  it('uses lg sizing, avoids premature blur errors before editing, and preserves counter hint alongside validation errors', async () => {
    const user = userEvent.setup();
    render(
      <RegistrationApplicationModal
        open
        eventTitle="Cloud Engineering Meetup"
        user={attendeeUser}
        submitting={false}
        formError={null}
        fieldErrors={{}}
        onClose={vi.fn()}
        onSubmit={vi.fn()}
      />,
    );

    const dialog = screen.getByRole('dialog', { name: 'Register for event' });
    expect(dialog).toHaveAttribute('data-size', 'lg');

    const textarea = screen.getByLabelText(/Reason for attending/i);
    expect(textarea).toHaveFocus();

    // Blurring before any interaction (e.g. StrictMode remount or direct Cancel) must not error prematurely.
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();

    // Typing an under-minimum value and blurring shows the validation alert AND keeps the counter hint visible.
    await user.click(textarea);
    await user.type(textarea, 'abc');
    await user.tab();

    expect(screen.getByRole('alert')).toHaveTextContent(/at least 10 characters/i);
    expect(screen.getByText('3/1000 characters (10 minimum).')).toBeInTheDocument();
    expect(textarea.getAttribute('aria-describedby')).toContain('registration-reason-error');
    expect(textarea.getAttribute('aria-describedby')).toContain('registration-reason-hint');
  });
});

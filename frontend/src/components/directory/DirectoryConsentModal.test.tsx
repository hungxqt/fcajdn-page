import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { DirectoryConsentModal } from './DirectoryConsentModal';
import * as api from '../../lib/api';
import type { DirectoryConsentView, TagSuggestionView } from '../../types/api';

const SUGGESTIONS: TagSuggestionView[] = [
  { slug: 'aws-serverless', label: 'AWS Serverless' },
  { slug: 'rust-backend', label: 'Rust & Backend' },
];

function makeConsent(overrides: Partial<DirectoryConsentView> = {}): DirectoryConsentView {
  return {
    event_id: 'ev-dir-1',
    directory_enabled: true,
    can_opt_in: true,
    opted_in: false,
    show_linkedin: true,
    show_github: true,
    focus_tags: ['aws-serverless'],
    networking_note: null,
    opted_in_at: null,
    withdrawn_at: null,
    updated_at: null,
    profile_preview: {
      name: 'Nguyễn Minh',
      has_avatar: false,
      avatar_version: 0,
      role_badges: ['attendee'],
      headline: 'Cloud Engineer',
      job_title: 'SRE',
      company_name: 'Cloud Co',
      occupation_status: 'working',
      cloud_experience_band: '1_3',
      has_linkedin_url: true,
      has_github_url: true,
      linkedin_url: 'https://www.linkedin.com/in/nguyen-minh',
      github_url: 'https://github.com/nguyen-minh',
      technical_interests: ['aws-serverless'],
    },
    ...overrides,
  };
}

describe('DirectoryConsentModal', () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('updates live card preview and submits opt-in consent', async () => {
    const updatedConsent = makeConsent({
      opted_in: true,
      show_linkedin: false,
      focus_tags: ['aws-serverless', 'rust-backend'],
      networking_note: 'Looking to discuss CDK patterns',
    });
    const upsertSpy = vi
      .spyOn(api, 'upsertMyDirectoryConsent')
      .mockResolvedValue(updatedConsent);
    const onUpdated = vi.fn();
    const onClose = vi.fn();
    const user = userEvent.setup();

    render(
      <MemoryRouter>
        <DirectoryConsentModal
          open
          onClose={onClose}
          eventId="ev-dir-1"
          eventTitle="AWS Community Day"
          consent={makeConsent()}
          suggestions={SUGGESTIONS}
          onUpdated={onUpdated}
        />
      </MemoryRouter>,
    );

    const dialog = screen.getByRole('dialog', { name: 'Attendee directory visibility' });
    expect(dialog).toBeInTheDocument();
    const nonRadixStyled = Array.from(dialog.querySelectorAll('[style]')).filter(
      (el) => !el.closest('[data-slot="checkbox"]') && el.getAttribute('aria-hidden') !== 'true',
    );
    expect(nonRadixStyled).toHaveLength(0);

    // Preview initially shows both LinkedIn & GitHub; unchecking LinkedIn hides it in preview.
    expect(screen.getByRole('link', { name: /LinkedIn/i })).toBeInTheDocument();
    await user.click(screen.getByLabelText(/Show my LinkedIn link/i));
    expect(screen.queryByRole('link', { name: /LinkedIn/i })).not.toBeInTheDocument();
    expect(screen.getByRole('link', { name: /GitHub/i })).toBeInTheDocument();

    // Enable opt-in & enter note.
    await user.click(
      screen.getByLabelText(/List my profile in this event’s Attendee Networking Directory/i),
    );
    await user.click(screen.getByRole('button', { name: '+ Rust & Backend' }));
    await user.type(
      screen.getByLabelText(/Short networking note/i),
      'Looking to discuss CDK patterns',
    );
    await user.click(screen.getByRole('button', { name: 'Save directory settings' }));

    await waitFor(() => expect(upsertSpy).toHaveBeenCalledTimes(1));
    expect(upsertSpy).toHaveBeenCalledWith('ev-dir-1', {
      opted_in: true,
      show_linkedin: false,
      show_github: true,
      focus_tags: ['aws-serverless', 'rust-backend'],
      networking_note: 'Looking to discuss CDK patterns',
      save_tags_to_profile: false,
    });
    expect(onUpdated).toHaveBeenCalledWith(updatedConsent);
    expect(onClose).toHaveBeenCalled();
  });

  it.each([false, true])(
    'saves an invalid LinkedIn link as hidden with previous opt-in set to %s',
    async (optedIn) => {
      const consent = makeConsent({ opted_in: optedIn, show_linkedin: true });
      consent.profile_preview.linkedin_url = 'https://n/a';
      const upsertSpy = vi.spyOn(api, 'upsertMyDirectoryConsent')
        .mockResolvedValue(makeConsent({ opted_in: true, show_linkedin: false }));
      const user = userEvent.setup();

      render(
        <MemoryRouter>
          <DirectoryConsentModal
            open
            onClose={vi.fn()}
            eventId="ev-dir-1"
            eventTitle="AWS Community Day"
            consent={consent}
            suggestions={SUGGESTIONS}
            onUpdated={vi.fn()}
          />
        </MemoryRouter>,
      );

      const linkedIn = screen.getByRole('checkbox', { name: /Show my LinkedIn link/i });
      expect(screen.queryByRole('link', { name: /LinkedIn/i })).toBeNull();
      expect(screen.getByRole('link', { name: 'Add or fix in Profile' })).toHaveAttribute(
        'href', '/me/profile#profile-linkedin',
      );

      if (optedIn) {
        expect(linkedIn).toBeChecked();
        expect(linkedIn).toBeEnabled();
        await user.click(linkedIn);
      } else {
        expect(linkedIn).toBeDisabled();
        await user.click(
          screen.getByLabelText(/List my profile in this event’s Attendee Networking Directory/i),
        );
      }
      expect(linkedIn).not.toBeChecked();

      await user.click(screen.getByRole('button', { name: 'Save directory settings' }));
      await waitFor(() => expect(upsertSpy).toHaveBeenCalledWith(
        'ev-dir-1', expect.objectContaining({ opted_in: true, show_linkedin: false }),
      ));
    },
  );

  it('allows immediate withdrawal when already opted in', async () => {
    const withdrawn = makeConsent({ opted_in: false, withdrawn_at: '2026-12-04T12:00:00Z' });
    const withdrawSpy = vi
      .spyOn(api, 'withdrawMyDirectoryConsent')
      .mockResolvedValue(withdrawn);
    const onUpdated = vi.fn();
    const user = userEvent.setup();

    render(
      <MemoryRouter>
        <DirectoryConsentModal
          open
          onClose={vi.fn()}
          eventId="ev-dir-1"
          eventTitle="AWS Community Day"
          consent={makeConsent({ opted_in: true })}
          suggestions={SUGGESTIONS}
          onUpdated={onUpdated}
        />
      </MemoryRouter>,
    );

    await user.click(screen.getByRole('button', { name: 'Withdraw from directory' }));
    await waitFor(() => expect(withdrawSpy).toHaveBeenCalledWith('ev-dir-1'));
    expect(onUpdated).toHaveBeenCalledWith(withdrawn);
  });
});

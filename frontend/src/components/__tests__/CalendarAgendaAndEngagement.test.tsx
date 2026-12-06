import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import * as calendarIcs from '../../lib/calendarIcs';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { MyEngagementPage } from '../../pages/me/MyEngagementPage';
import { registerWave5WebComponents } from '../../web-components';
import type { MyCalendarFeedView, PublicProgramItemView, UserView } from '../../types/api';
import { AgendaList } from '../events/AgendaList';

function jsonResp(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function buildUser(): UserView {
  return {
    id: 'user-cal-1',
    email: 'member@example.test',
    name: 'Le Minh Tuan',
    role: 'user',
    status: 'active',
    email_verified: true,
    created_at: '2026-09-01T00:00:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-09-02T00:00:00Z' },
    verification: { status: 'verified', method: 'email_link', verified_at: '2026-09-02T00:00:00Z' },
    pending_email_change: null,
    avatar_version: '0',
    avatar: null,
    has_password: true,
    mfa_enabled: false,
    mfa_enabled_at: null,
    headline: null,
    default_speaker_bio: null,
    github_url: null,
    linkedin_url: null,
    website_url: null,
    technical_interests: [],
    personalization_enabled: true,
    profile: {
      occupation_status: 'working',
      school_name: null,
      cloud_experience_band: '1_3',
      job_title: 'Platform Engineer',
      company_name: 'FCAJ',
      linkedin_url: null,
      facebook_url: null,
      complete: true,
      missing_fields: [],
    },
  };
}

describe('P4-F07 AgendaList per-talk .ics and MyEngagementPage calendar controls', () => {
  beforeEach(() => {
    registerWave5WebComponents();
    clearCsrfToken();
    setCsrfToken('csrf-test-tok');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    clearCsrfToken();
  });

  it('renders "Add talk (.ics)" only on scheduled approved speaker talks and triggers downloadSessionIcs', async () => {
    const downloadSpy = vi.spyOn(calendarIcs, 'downloadSessionIcs').mockResolvedValue();

    const scheduledTalk: PublicProgramItemView = {
      submission_id: 'sub-scheduled-1',
      topic_title: 'Serverless Patterns on AWS',
      topic_description: 'Deep dive.',
      tags: ['aws'],
      estimated_duration_minutes: 45,
      session_starts_at: '2026-12-20T03:00:00Z',
      session_ends_at: '2026-12-20T03:45:00Z',
      session_room: 'Hall A',
      display_order: 1,
      speaker: {
        id: 'spk-1',
        name: 'Alice',
        headline: null,
        bio: null,
        avatar_url: null,
        github_url: null,
        linkedin_url: null,
        website_url: null,
        has_portfolio: false,
      },
      co_speakers: [],
      shared_slide: null,
      recording_url: null,
      repo_url: null,
    };

    const unscheduledTalk: PublicProgramItemView = {
      ...scheduledTalk,
      submission_id: 'sub-tba-2',
      topic_title: 'TBA Lightning Talk',
      session_starts_at: null,
      session_ends_at: null,
      session_room: null,
      display_order: 2,
    };

    const { container } = render(
      <AgendaList
        eventId="ev-99"
        program={{
          data: [scheduledTalk, unscheduledTalk],
          meta: { page: 1, page_size: 20, total_items: 2, total_pages: 1 },
        }}
        agendaItems={[
          {
            id: 'admin-slot-1',
            title: 'Registration & Coffee',
            description: null,
            speaker_name: null,
            room: 'Lobby',
            display_order: 0,
            starts_at: '2026-12-20T02:00:00Z',
            ends_at: '2026-12-20T02:30:00Z',
          },
        ]}
        loading={false}
        error={null}
        onRetry={() => {}}
      />,
    );

    const talkButtons = screen.getAllByRole('button', { name: /Download \.ics for talk:/i });
    expect(talkButtons).toHaveLength(1);
    expect(talkButtons[0]).toHaveAccessibleName('Download .ics for talk: Serverless Patterns on AWS');
    expect(container.querySelector('[style]')).toBeNull();

    fireEvent.click(talkButtons[0]);
    await waitFor(() => {
      expect(downloadSpy).toHaveBeenCalledWith('ev-99', 'sub-scheduled-1', expect.any(AbortSignal));
    });
  });

  it('supports calendar feed preferences update, token rotate, subscribe dialog, and soft-revoke on MyEngagementPage', async () => {
    let feedState: MyCalendarFeedView = {
      has_token: true,
      public_feed_url: 'https://events.fcaj.test/api/v1/events/feed.ics',
      feed_url: null,
      rotated_at: '2026-12-01T08:00:00Z',
      last_fetched_at: '2026-12-02T09:00:00Z',
      revoked_at: null,
      include_volunteer_shifts: true,
      reminder_minutes: 15,
    };
    let patchCalls = 0;
    let deleteCalls = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input instanceof Request ? input.url : String(input);
      const method = (init?.method || 'GET').toUpperCase();

      if (url.endsWith('/api/v1/auth/me')) {
        return jsonResp(buildUser());
      }
      if (url.includes('/api/v1/me/co-speaker-invitations')) {
        return jsonResp({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 0 } });
      }
      if (url.endsWith('/api/v1/me/badges')) {
        return jsonResp({ badges: [] });
      }
      if (url.includes('/api/v1/me/certificates')) {
        return jsonResp({ data: [], meta: { page: 1, page_size: 10, total_items: 0, total_pages: 0 } });
      }
      if (url.includes('/api/v1/me/recaps')) {
        return jsonResp({ data: [], meta: { page: 1, page_size: 10, total_items: 0, total_pages: 0 } });
      }
      if (url.endsWith('/api/v1/me/calendar-feed') && method === 'GET') {
        return jsonResp(feedState);
      }
      if (url.endsWith('/api/v1/me/calendar-feed') && method === 'PATCH') {
        patchCalls += 1;
        const body = JSON.parse(String(init?.body || '{}')) as Partial<MyCalendarFeedView>;
        feedState = {
          ...feedState,
          include_volunteer_shifts: body.include_volunteer_shifts ?? feedState.include_volunteer_shifts,
          reminder_minutes: body.reminder_minutes !== undefined ? body.reminder_minutes : feedState.reminder_minutes,
        };
        return jsonResp(feedState);
      }
      if (url.endsWith('/api/v1/me/calendar-feed') && method === 'DELETE') {
        deleteCalls += 1;
        feedState = {
          ...feedState,
          has_token: false,
          feed_url: null,
          rotated_at: null,
          revoked_at: '2026-12-06T10:00:00Z',
        };
        return jsonResp(feedState);
      }
      if (url.endsWith('/api/v1/me/calendar-feed/rotate') && method === 'POST') {
        feedState = {
          ...feedState,
          has_token: true,
          feed_url: 'https://events.fcaj.test/api/v1/calendar/me/new-rotated-secret.ics',
          rotated_at: '2026-12-06T10:05:00Z',
          revoked_at: null,
        };
        return jsonResp(feedState);
      }
      return jsonResp({}, 404);
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/me/engagement']}>
        <AuthProvider>
          <MyEngagementPage />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Personal .ics calendar subscription')).toBeInTheDocument();
    expect(screen.getByText('Active')).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();

    // Update reminder preference via PATCH.
    const reminderSelect = screen.getByLabelText(/Default event reminder/i);
    expect(reminderSelect).toHaveValue('15');
    fireEvent.change(reminderSelect, { target: { value: '60' } });
    await waitFor(() => expect(patchCalls).toBe(1));
    expect(reminderSelect).toHaveValue('60');

    // Toggle volunteer shifts checkbox via PATCH.
    const shiftsCheckbox = screen.getByLabelText(/Include approved volunteer shifts/i);
    fireEvent.click(shiftsCheckbox);
    await waitFor(() => expect(patchCalls).toBe(2));

    // Revoke URL opens native confirmation dialog and calls DELETE.
    fireEvent.click(screen.getByRole('button', { name: /Revoke URL/i }));
    const confirmDialog = await waitFor(() => {
      const dlg = document.querySelector('dialog[open]');
      expect(dlg).not.toBeNull();
      return dlg as HTMLDialogElement;
    });
    fireEvent.click(within(confirmDialog).getByRole('button', { name: 'Revoke URL' }));

    await waitFor(() => expect(deleteCalls).toBe(1));
    expect(await screen.findByText('Revoked')).toBeInTheDocument();

    // Generating a new URL shows secret link once and opens Subscribe dialog.
    fireEvent.click(screen.getByRole('button', { name: /Generate private URL/i }));
    expect(
      await screen.findByText('https://events.fcaj.test/api/v1/calendar/me/new-rotated-secret.ics'),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Subscribe in calendar app/i })).toBeInTheDocument();
  });
});

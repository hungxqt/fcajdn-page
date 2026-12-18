import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../../lib/apiError';
import * as api from '../../lib/api';
import type { DirectoryListResponse, EventView } from '../../types/api';
import { EventDirectoryPage } from './EventDirectoryPage';

function makeEvent(): EventView {
  return {
    id: 'ev-1',
    title: 'AWS Cloud Builders Da Nang',
    description: 'Community event',
    selection_criteria_note: null,
    status: 'published',
    starts_at: '2026-12-10T02:00:00Z',
    ends_at: '2026-12-10T06:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'in_person',
      venue_name: 'FPT Complex',
      venue_address: 'Da Nang',
      online_url: null,
    },
    capacity: 100,
    registered_count: 50,
    seats_remaining: 50,
    registration_opens_at: null,
    registration_closes_at: null,
    registration_window: { opens_at: null, closes_at: null, is_open: true },
    speaker_application_window: { enabled: true, closes_at: null, is_open: true },
    speaker_materials_closes_at: null,
    max_speakers: null,
    approved_speaker_count: 2,
    banner_version: '0',
    banner: null,
    published_at: '2026-11-20T00:00:00Z',
    cancelled_at: null,
    cancellation_reason: null,
    has_recap: false,
    has_recording: false,
    recap_markdown: null,
    recording_url: null,
    series: null,
    topic_tags: [],
    qa_enabled: true,
    qa_require_check_in: false,
    networking_directory_enabled: true,
    live_engagement_enabled: true,
    intake_questions: [],
    created_at: '2026-11-01T00:00:00Z',
    updated_at: '2026-11-01T00:00:00Z',
    viewer: null,
  };
}

function makeDirectoryResponse(overrides: Partial<DirectoryListResponse> = {}): DirectoryListResponse {
  return {
    event_id: 'ev-1',
    directory_enabled: true,
    data: [
      {
        member_id: 'mem-1',
        name: 'Trần Anh Tuấn',
        has_avatar: false,
        avatar_version: 0,
        role_badges: ['speaker'],
        headline: 'AWS Community Builder',
        job_title: 'Solutions Architect',
        company_name: 'Tech Viet',
        occupation_status: 'working',
        cloud_experience_band: '3_5',
        linkedin_url: 'https://www.linkedin.com/in/tuan',
        github_url: null,
        focus_tags: ['aws-serverless'],
        networking_note: 'Ask me about Lambda cold starts',
      },
    ],
    meta: { page: 1, page_size: 12, total_pages: 1, total_items: 1 },
    facets: {
      total_opted_in: 1,
      speaker_count: 1,
      attendee_count: 0,
      student_count: 0,
      working_count: 1,
      exp_lt_1_count: 0,
      exp_1_3_count: 0,
      exp_3_5_count: 1,
      exp_gt_5_count: 0,
      tags: [{ slug: 'aws-serverless', label: 'AWS Serverless', count: 1 }],
    },
    my_consent: {
      event_id: 'ev-1',
      directory_enabled: true,
      can_opt_in: true,
      opted_in: false,
      show_linkedin: true,
      show_github: true,
      focus_tags: [],
      networking_note: null,
      opted_in_at: null,
      withdrawn_at: null,
      updated_at: null,
      profile_preview: {
        name: 'Current User',
        has_avatar: false,
        avatar_version: 0,
        role_badges: ['attendee'],
        headline: null,
        job_title: 'Developer',
        company_name: null,
        occupation_status: 'working',
        cloud_experience_band: '1_3',
        has_linkedin_url: false,
        has_github_url: false,
        linkedin_url: null,
        github_url: null,
        technical_interests: [],
      },
    },
    ...overrides,
  };
}

describe('EventDirectoryPage', () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('renders opted-in cards, updates filters, and avoids inline styles', async () => {
    vi.spyOn(api, 'apiFetch').mockResolvedValue(makeEvent());
    vi.spyOn(api, 'getTagSuggestions').mockResolvedValue({
      tags: [{ slug: 'aws-serverless', label: 'AWS Serverless' }],
    });
    const dirSpy = vi
      .spyOn(api, 'getEventDirectory')
      .mockResolvedValue(makeDirectoryResponse());

    const user = userEvent.setup();
    const { container } = render(
      <MemoryRouter initialEntries={['/events/ev-1/directory']}>
        <Routes>
          <Route path="/events/:eventId/directory" element={<EventDirectoryPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Trần Anh Tuấn')).toBeInTheDocument();
    expect(screen.getByText('Ask me about Lambda cold starts')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /LinkedIn/i })).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();

    await user.selectOptions(screen.getByLabelText('Role'), 'speaker');
    await waitFor(() =>
      expect(dirSpy).toHaveBeenCalledWith(
        'ev-1',
        expect.objectContaining({ role: 'speaker' }),
        expect.anything(),
      ),
    );
  });

  it('offers consent withdrawal even when directory_disabled error is returned', async () => {
    vi.spyOn(api, 'apiFetch').mockResolvedValue(makeEvent());
    vi.spyOn(api, 'getTagSuggestions').mockResolvedValue({ tags: [] });
    vi.spyOn(api, 'getEventDirectory').mockRejectedValue(
      new ApiError({
        status: 403,
        code: 'directory_disabled',
        description: 'Directory disabled',
      }),
    );
    vi.spyOn(api, 'getMyDirectoryConsent').mockResolvedValue(
      makeDirectoryResponse().my_consent && {
        ...makeDirectoryResponse().my_consent,
        directory_enabled: false,
        can_opt_in: false,
        opted_in: true,
      },
    );

    render(
      <MemoryRouter initialEntries={['/events/ev-1/directory']}>
        <Routes>
          <Route path="/events/:eventId/directory" element={<EventDirectoryPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(
      await screen.findByRole('button', { name: 'Withdraw my listing' }),
    ).toBeInTheDocument();
  });
});

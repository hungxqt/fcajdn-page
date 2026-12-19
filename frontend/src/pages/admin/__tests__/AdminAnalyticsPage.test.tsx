import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { clearCsrfToken, setCsrfToken } from '../../../lib/csrf';
import { AdminAnalyticsPage } from '../AdminAnalyticsPage';
import type { AdminAnalyticsOverviewView } from '../../../types/api';

function buildOverview(overrides?: Partial<AdminAnalyticsOverviewView>): AdminAnalyticsOverviewView {
  return {
    granularity: 'monthly',
    timezone: 'Asia/Ho_Chi_Minh',
    all_time: false,
    kpis: {
      total_events: 10,
      published_events: 2,
      completed_events: 8,
      draft_events: 3,
      cancelled_events: 1,
      total_registrations: 200,
      total_check_ins: 160,
      overall_check_in_rate_pct: 80,
      total_speaker_submissions: 18,
      approved_speaker_submissions: 12,
      repeat_attendee_count: 45,
      retention_rate_pct: 37.5,
      total_qa_questions: 54,
      avg_feedback_rating: 4.7,
      total_community_members: 320,
      total_accounts_all_statuses: 335,
      active_community_members: 295,
      unique_participants: 120,
      window_repeat_rate_pct: 37.5,
      lifetime_return_rate_pct: 52.0,
      events_per_month: 0.83,
      tracked_events_count: 8,
      tracked_conversion_rate_pct: 82.0,
      no_show_rate_pct: 18.0,
      knowledge_sharing_hours: 15.5,
      participant_learning_hours: 310,
      reconfirmation_confirmed_rate_pct: 91.5,
      seats_released_via_reconfirmation: 6,
    },
    cohorts: [
      {
        month: '2026-11',
        period_key: '2026-11',
        events_count: 2,
        unique_attendees: 50,
        new_attendees: 30,
        returning_attendees: 20,
        registrations_count: 60,
        check_ins_count: 50,
        knowledge_sharing_hours: 3.5,
      },
    ],
    funnel: {
      attendee_applied: 240,
      attendee_approved: 200,
      attendee_checked_in: 160,
      speaker_applied: 18,
      speaker_approved: 12,
      feedback_submitted: 90,
    },
    series_breakdown: [
      {
        id: 'series-1',
        slug: 'rust-danang',
        title: 'Rust Da Nang',
        events_count: 5,
        total_registered: 120,
        total_checked_in: 100,
        check_in_rate_pct: 83.3,
      },
    ],
    topic_tags_breakdown: [
      { tag: 'rust', events_count: 6, total_registered: 140, total_checked_in: 112 },
    ],
    attribution_summary: {
      total_attributed_applicants: 80,
      by_channel: [],
      top_sources: [],
      top_campaigns: [],
    },
    speakers: {
      total_submissions: 18,
      approved_submissions: 12,
      rejected_submissions: 2,
      pending_submissions: 4,
      approval_rate_pct: 66.7,
      unique_approved_speakers: 9,
      first_time_speakers: 5,
      repeat_speakers: 4,
      co_speakers_approved: 2,
      submissions_with_slides: 8,
      submissions_with_recording: 6,
      submissions_with_repo: 5,
    },
    volunteers: {
      total_roles: 8,
      total_capacity: 20,
      approved_assignments: 16,
      completed_assignments: 14,
      no_show_assignments: 1,
      unique_volunteers: 10,
      role_fill_rate_pct: 75,
      completion_rate_pct: 93.3,
      volunteer_hours: 28,
    },
    resources: {
      published_curated_resources: 12,
      total_federated_resources: 31,
      curated_access_count: 140,
      derived_access_count: 85,
      total_resource_accesses: 225,
      healthy_resources: 30,
      broken_resources: 1,
      top_categories: [{ label: 'guide', count: 7 }],
    },
    topics: {
      total_requests: 15,
      open_requests: 6,
      accepted_for_cfp_requests: 4,
      scheduled_requests: 2,
      delivered_requests: 5,
      total_votes: 92,
      unique_voters: 41,
      delivery_rate_pct: 33.3,
      top_topics: [
        {
          title: 'Async Rust on AWS Lambda',
          status: 'scheduled',
          votes_count: 24,
          is_delivered: true,
        },
      ],
    },
    engagement: {
      total_qa_questions: 54,
      answered_qa_questions: 48,
      total_reactions: 400,
      total_polls: 12,
      total_poll_votes: 185,
      total_feedback_responses: 90,
      avg_feedback_rating: 4.7,
      total_photo_albums: 4,
      total_photos: 68,
    },
    attribution_channels: [
      {
        source: 'referral_code',
        registrations_count: 45,
        check_ins_count: 40,
        check_in_rate_pct: 88.9,
        share_of_registrations_pct: 56.3,
      },
    ],
    ops_friction: {
      pending_applications_count: 5,
      rejected_applications_count: 12,
      waitlisted_registrations_count: 0,
      cancelled_registrations_count: 9,
      reconfirmation_requested_count: 100,
      reconfirmation_confirmed_count: 91,
      reconfirmation_declined_count: 4,
      reconfirmation_expired_count: 2,
      no_show_count: 28,
      no_show_rate_pct: 18.0,
      median_approval_latency_hours: 3.4,
    },
    ...overrides,
  };
}

describe('AdminAnalyticsPage', () => {
  beforeEach(() => {
    setCsrfToken('csrf-analytics-admin');
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  it('renders cross-domain cards and updates overview + CSV params when switching to All time and Quarterly', async () => {
    const requestedUrls: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      requestedUrls.push(url);
      if (url.includes('/api/v1/admin/analytics/overview?')) {
        const isQuarterlyAll = url.includes('all_time=true') && url.includes('granularity=quarterly');
        return new Response(
          JSON.stringify(
            buildOverview(
              isQuarterlyAll
                ? {
                    all_time: true,
                    granularity: 'quarterly',
                    cohorts: [
                      {
                        month: '2026-Q4',
                        period_key: '2026-Q4',
                        events_count: 4,
                        unique_attendees: 85,
                        new_attendees: 45,
                        returning_attendees: 40,
                        registrations_count: 100,
                        check_ins_count: 85,
                        knowledge_sharing_hours: 6.0,
                      },
                    ],
                  }
                : {},
            ),
          ),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        );
      }
      return new Response(JSON.stringify({ data: [] }), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      });
    });

    const { container } = render(
      <MemoryRouter>
        <AdminAnalyticsPage />
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByText('Longitudinal analytics')).toBeTruthy();
      expect(screen.getByText('Speakers & CFP pipeline')).toBeTruthy();
    });

    expect(screen.getByRole('link', { name: 'Compare events' })).toHaveAttribute('href', '/admin/analytics/compare');
    expect(screen.getByText('Volunteers & operational friction')).toBeTruthy();
    expect(screen.getByText('Resources & library health')).toBeTruthy();
    expect(screen.getByText('Topic bank & live engagement')).toBeTruthy();
    expect(screen.getByText('Discovery attribution channels')).toBeTruthy();
    expect(screen.getByText('Async Rust on AWS Lambda')).toBeTruthy();
    expect(screen.getByText('referral_code')).toBeTruthy();
    expect(screen.getByText('3.4h')).toBeTruthy();
    expect(container.querySelectorAll('[style]')).toHaveLength(0);
    expect(screen.getByRole('link', { name: 'Public impact page' })).toHaveAttribute('href', '/impact');
    const builder = screen.getByRole('button', { name: 'Share links & codes' });
    builder.focus();
    fireEvent.click(builder);
    const dialog = await screen.findByRole('dialog', { name: 'Referral codes & share link builder' });
    fireEvent.keyDown(dialog, { key: 'Escape' });
    await waitFor(() => expect(builder).toHaveFocus());

    fireEvent.change(screen.getByLabelText('Lookback window'), { target: { value: 'all' } });
    fireEvent.change(screen.getByLabelText('Granularity'), { target: { value: 'quarterly' } });

    await waitFor(() => {
      expect(screen.getAllByText('2026-Q4').length).toBeGreaterThan(0);
    });
    expect(
      requestedUrls.some(
        (u) =>
          u.includes('/api/v1/admin/analytics/overview') &&
          u.includes('all_time=true') &&
          u.includes('granularity=quarterly'),
      ),
    ).toBe(true);
  });
});

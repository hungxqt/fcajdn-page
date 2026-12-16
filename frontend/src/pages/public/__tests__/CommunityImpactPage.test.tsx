import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { CommunityImpactPage } from '../CommunityImpactPage';
import type { PublicCommunityImpactView } from '../../../types/api';

function buildSampleImpact(overrides?: Partial<PublicCommunityImpactView>): PublicCommunityImpactView {
  return {
    generated_at: '2026-12-06T09:00:00Z',
    window: '12m',
    granularity: 'monthly',
    timezone: 'Asia/Ho_Chi_Minh',
    headline: {
      total_community_members: 240,
      active_community_members: 210,
      unique_participants: 150,
      completed_events: 14,
      upcoming_events: 2,
      events_per_month: 1.17,
      knowledge_sharing_hours: 24.5,
      participant_learning_hours: 380,
      retention_rate_pct: 42.5,
      total_qa_questions: 88,
      total_reactions: 640,
      total_poll_votes: 215,
      avg_feedback_rating: null,
      feedback_response_count: 3,
    },
    timeline: [
      {
        period_key: '2026-11',
        events_count: 2,
        unique_participants: 55,
        new_participants: 32,
        returning_participants: 23,
        knowledge_sharing_hours: 4.0,
      },
    ],
    speakers: {
      unique_speakers: 18,
      first_time_speakers: 11,
      returning_speakers: 7,
      total_talks_delivered: 22,
    },
    volunteers: {
      unique_volunteers: 19,
      completed_shifts: 31,
      volunteer_hours: 62.5,
    },
    resources: {
      published_resources_total: 42,
      published_slides: 18,
      published_recordings: 10,
      published_repositories: 9,
      supplemental_guides: 5,
      total_resource_accesses: null,
    },
    topics: {
      topics_suggested: 20,
      topics_delivered: 9,
      total_votes: 135,
      fulfillment_rate_pct: 45,
    },
    series_highlights: [
      {
        id: '00000000-0000-0000-0000-000000000001',
        slug: 'cloud-systems-dn',
        title: 'Cloud Systems Da Nang',
        events_count: 8,
        unique_participants: 95,
        knowledge_sharing_hours: 14.5,
      },
    ],
    top_tags: [
      { tag: 'rust', events_count: 5, unique_participants: 80 },
      { tag: 'serverless', events_count: 4, unique_participants: 65 },
    ],
    ...overrides,
  };
}

describe('CommunityImpactPage', () => {
  let cspViolations: SecurityPolicyViolationEvent[] = [];
  const onCsp = (e: Event) => cspViolations.push(e as SecurityPolicyViolationEvent);

  beforeEach(() => {
    cspViolations = [];
    window.addEventListener('securitypolicyviolation', onCsp);
  });

  afterEach(() => {
    window.removeEventListener('securitypolicyviolation', onCsp);
    expect(cspViolations).toHaveLength(0);
    cleanup();
    vi.restoreAllMocks();
  });

  it('loads public impact metrics, suppresses low-n rating cleanly, and avoids admin/PII terminology', async () => {
    const requestedUrls: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      requestedUrls.push(url);
      if (url.includes('granularity=quarterly')) {
        return new Response(
          JSON.stringify(
            buildSampleImpact({
              window: 'all',
              granularity: 'quarterly',
              headline: {
                ...buildSampleImpact().headline,
                avg_feedback_rating: 4.8,
                feedback_response_count: 18,
              },
              timeline: [
                {
                  period_key: '2026-Q4',
                  events_count: 4,
                  unique_participants: 90,
                  new_participants: 50,
                  returning_participants: 40,
                  knowledge_sharing_hours: 7.5,
                },
              ],
            }),
          ),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        );
      }
      return new Response(JSON.stringify(buildSampleImpact()), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      });
    });

    const { container } = render(
      <MemoryRouter>
        <CommunityImpactPage />
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByText('Community Impact Dashboard')).toBeTruthy();
      expect(screen.getByText('210')).toBeTruthy();
    });

    expect(screen.getByText('Pending')).toBeTruthy();
    expect(screen.getByText('Timezone: Asia/Ho_Chi_Minh')).toBeTruthy();
    const period = screen.getByRole('group', { name: 'Period' });
    const groupBy = screen.getByRole('group', { name: 'Group by' });
    expect(within(period).getByRole('button', { pressed: true })).toBeInTheDocument();
    expect(within(groupBy).getByRole('button', { pressed: true })).toBeInTheDocument();
    const updated = screen.getByText(/Updated/, { selector: 'p' });
    expect(updated.querySelector('time')).toHaveAttribute('datetime', '2026-12-06T09:00:00Z');
    expect(screen.getByText('Cloud Systems Da Nang')).toBeTruthy();
    expect(screen.getByText('#rust')).toBeTruthy();

    const fullText = container.textContent ?? '';
    expect(fullText).not.toMatch(/no-show|no_show|approval latency|draft_events/i);
    expect(container.querySelectorAll('[style]')).toHaveLength(0);

    fireEvent.click(screen.getByRole('button', { name: 'All time' }));
    fireEvent.click(screen.getByRole('button', { name: 'Quarterly' }));

    await waitFor(() => {
      expect(screen.getByText('4.8 / 5')).toBeTruthy();
      expect(screen.getAllByText('2026-Q4').length).toBeGreaterThan(0);
    });

    expect(requestedUrls.some((u) => u.includes('window=all') && u.includes('granularity=quarterly'))).toBe(true);
  });
});

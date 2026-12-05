import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { AttributionFunnelSection } from './AttributionFunnelSection';
import { ReferralCodesManagerPanel } from './ReferralCodesManagerModal';
import type { ReferralCodeView } from '../../types/api';

function jsonResp(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

describe('AttributionFunnelSection & ReferralCodesManagerPanel', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('renders Phase 2 baseline caption, channel funnel rates, and zero inline styles', () => {
    const onManage = vi.fn();
    const { container } = render(
      <AttributionFunnelSection
        attributionSummary={{
          total_attributed_applicants: 6,
          by_channel: [
            {
              source_channel: 'referral_code',
              source_key: 'referral_code',
              label: null,
              partner_category: null,
              applied_count: 4,
              confirmed_count: 3,
              checked_in_count: 2,
              confirm_rate_pct: 75,
              show_up_rate_pct: 66.7,
            },
            {
              source_channel: 'utm',
              source_key: 'utm',
              label: null,
              partner_category: null,
              applied_count: 2,
              confirmed_count: 1,
              checked_in_count: 1,
              confirm_rate_pct: 50,
              show_up_rate_pct: 100,
            },
          ],
          top_sources: [
            {
              source_channel: 'referral_code',
              source_key: 'dut-aws-club',
              label: 'DUT AWS Cloud Club',
              partner_category: 'university',
              applied_count: 4,
              confirmed_count: 3,
              checked_in_count: 2,
              confirm_rate_pct: 75,
              show_up_rate_pct: 66.7,
            },
          ],
          top_campaigns: [
            {
              utm_source: 'facebook',
              utm_campaign: 'meetup14',
              applied_count: 2,
              confirmed_count: 1,
              checked_in_count: 1,
            },
          ],
        }}
        onManageReferralCodes={onManage}
      />,
    );

    expect(screen.getByText(/Attribution tracking active from Phase 2 onward/i)).toBeInTheDocument();
    expect(screen.getByText('6 attributed applicants')).toBeInTheDocument();
    expect(screen.getByText('DUT AWS Cloud Club')).toBeInTheDocument();
    expect(screen.getAllByText('75%').length).toBeGreaterThan(0);
    expect(screen.getAllByText('66.7%').length).toBeGreaterThan(0);
    expect(screen.getByText('75% / 66.7%')).toBeInTheDocument();
    expect(container.querySelectorAll('[style]')).toHaveLength(0);

    fireEvent.click(screen.getByRole('button', { name: /Manage referral codes/i }));
    expect(onManage).toHaveBeenCalledTimes(1);
  });

  it('creates a referral code and copies built share URL with aria-live announcement', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });

    let codes: ReferralCodeView[] = [
      {
        id: 'code-1',
        code: 'aws-dn',
        label: 'AWS Da Nang Global',
        partner_category: 'community_partner',
        event_id: null,
        event_title: null,
        is_active: true,
        applied_count: 5,
        confirmed_count: 4,
        checked_in_count: 3,
        created_at: '2026-12-01T00:00:00Z',
      },
    ];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      const method = init?.method ?? 'GET';
      if (url === '/api/v1/auth/csrf') return jsonResp({ csrf_token: 'test-csrf' });
      if (url.startsWith('/api/v1/admin/referral-codes') && method === 'GET') {
        return jsonResp({ codes });
      }
      if (url === '/api/v1/admin/referral-codes' && method === 'POST') {
        const created = {
          id: 'code-2',
          code: 'speaker-minh',
          label: 'Speaker Minh',
          partner_category: 'speaker',
          event_id: 'ev-1',
          event_title: 'AWS Meetup',
          is_active: true,
          applied_count: 0,
          confirmed_count: 0,
          checked_in_count: 0,
          created_at: '2026-12-02T00:00:00Z',
        };
        codes = [created, ...codes];
        return jsonResp(created, 201);
      }
      return jsonResp({}, 404);
    });

    render(
      <ReferralCodesManagerPanel
        fixedEventId="ev-1"
        fixedEventTitle="AWS Meetup"
        isGlobalAdmin={true}
      />,
    );

    expect(await screen.findByText('AWS Da Nang Global')).toBeInTheDocument();

    fireEvent.change(screen.getByRole('textbox', { name: /Referral code/i }), {
      target: { value: 'speaker-minh' },
    });
    fireEvent.change(screen.getByRole('textbox', { name: /Partner or campaign label/i }), {
      target: { value: 'Speaker Minh' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Create referral code' }));

    expect(await screen.findByText('Speaker Minh')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Copy share link/i }));
    await waitFor(() => {
      expect(writeText).toHaveBeenCalledTimes(1);
    });
    expect(writeText.mock.calls[0][0]).toContain('/events/ev-1?ref=speaker-minh');
    expect(screen.getAllByText('Share link copied').length).toBeGreaterThan(0);
  });
});

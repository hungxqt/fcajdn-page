import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { clearCsrfToken, setCsrfToken } from '@/lib/csrf';
import type { AdminFeatureSwitchesView, AdminFeatureSwitchView } from '@/types/api';
import { AdminFeatureSwitchesSection } from './AdminFeatureSwitchesSection';

vi.mock('@/hooks/useEventStream', () => ({ useEventStream: vi.fn(), useEventStreamSubscriptions: vi.fn() }));

const stepUpProps = vi.hoisted(() => ({ last: null as null | Record<string, unknown> }));
vi.mock('../account/StepUpModal', () => ({
  StepUpModal: (props: {
    action: string;
    googleRedirectAfter?: string;
    onVerified: () => void;
    onClose: () => void;
  }) => {
    stepUpProps.last = props;
    return (
      <div role="dialog" aria-label="Verify your identity">
        <span data-testid="step-up-action">{props.action}</span>
        <span data-testid="step-up-return">{props.googleRedirectAfter}</span>
        <button type="button" onClick={() => void props.onVerified()}>
          Verify
        </button>
      </div>
    );
  },
}));

const URL = '/api/v1/admin/settings/feature-switches';

function leaderboardRow(overrides: Partial<AdminFeatureSwitchView> = {}): AdminFeatureSwitchView {
  return {
    key: 'community_leaderboard_enabled',
    label: 'Community leaderboard',
    description: 'Public leaderboard and contribution pages.',
    enabled: false,
    can_edit: true,
    requires_step_up: true,
    rollout: { ready: true, missing: [] },
    updated_at: '2026-12-20T03:02:11Z',
    updated_by: { id: 'admin-2', name: 'Lan Admin' },
    ...overrides,
  };
}

function inkRow(overrides: Partial<AdminFeatureSwitchView> = {}): AdminFeatureSwitchView {
  return {
    key: 'ink_theme_enabled',
    label: 'Ink theme',
    description: 'Lets visitors switch between Light and Ink.',
    enabled: true,
    can_edit: true,
    requires_step_up: false,
    rollout: null,
    updated_at: null,
    updated_by: null,
    ...overrides,
  };
}

function view(switches: AdminFeatureSwitchView[]): AdminFeatureSwitchesView {
  return { switches, recent_audits: [] };
}

type Handler = (body: Record<string, unknown>) => Response | Promise<Response>;

function mockApi(initial: AdminFeatureSwitchesView, onPatch: Handler) {
  const patches: Record<string, unknown>[] = [];
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = typeof input === 'string' ? input : input instanceof Request ? input.url : String(input);
    const method = (init?.method ?? 'GET').toUpperCase();
    if (url.startsWith(URL) && method === 'PATCH') {
      const body = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
      patches.push(body);
      return onPatch(body);
    }
    if (url.startsWith(URL)) return Response.json(initial);
    return Response.json({}, { status: 404 });
  });
  return patches;
}

function renderSection() {
  return render(
    <MemoryRouter initialEntries={['/admin/settings']}>
      <AdminFeatureSwitchesSection />
    </MemoryRouter>,
  );
}

describe('AdminFeatureSwitchesSection (Addendum 1, design 4.15)', () => {
  beforeEach(() => {
    setCsrfToken('test-csrf');
    stepUpProps.last = null;
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearCsrfToken();
    cleanup();
  });

  it('renders native switches with descriptions and last-changed metadata', async () => {
    mockApi(view([leaderboardRow(), inkRow()]), () => Response.json({}));
    renderSection();
    const leaderboard = await screen.findByRole('switch', { name: 'Community leaderboard' });
    expect(leaderboard).not.toBeChecked();
    expect(leaderboard).toHaveAttribute('type', 'checkbox');
    expect(leaderboard).toHaveAccessibleDescription(/Public leaderboard and contribution pages\./);
    expect(leaderboard).toHaveAccessibleDescription(/Last changed .* by Lan Admin/);
    expect(screen.getByRole('switch', { name: 'Ink theme' })).toBeChecked();
  });

  it('keeps a read-only row disabled with the capability hint', async () => {
    mockApi(view([leaderboardRow({ can_edit: false, rollout: null }), inkRow()]), () => Response.json({}));
    renderSection();
    const leaderboard = await screen.findByRole('switch', { name: 'Community leaderboard' });
    expect(leaderboard).toBeDisabled();
    expect(leaderboard).toHaveAccessibleDescription(/Requires the contributions configure capability/);
    expect(screen.getByRole('switch', { name: 'Ink theme' })).toBeEnabled();
  });

  it('shows a pending state and disables the switches until the response arrives', async () => {
    let release: (r: Response) => void = () => {};
    mockApi(view([leaderboardRow(), inkRow()]), () => new Promise<Response>((resolve) => {
      release = resolve;
    }));
    renderSection();
    const ink = await screen.findByRole('switch', { name: 'Ink theme' });
    fireEvent.click(ink);
    expect(await screen.findByText('Saving...')).toBeInTheDocument();
    expect(ink).toBeDisabled();
    expect(screen.getByRole('switch', { name: 'Community leaderboard' })).toBeDisabled();
    release(Response.json(view([leaderboardRow(), inkRow({ enabled: false })])));
    await waitFor(() => expect(ink).not.toBeChecked());
    expect(ink).toBeEnabled();
    expect(screen.queryByText('Saving...')).not.toBeInTheDocument();
    expect(screen.getByText('Ink theme is now off.')).toBeInTheDocument();
  });

  it('opens the step-up modal on 403 step_up_required and retries the same change after it', async () => {
    let calls = 0;
    const patches = mockApi(view([leaderboardRow(), inkRow()]), () => {
      calls += 1;
      if (calls === 1) {
        return Response.json(
          {
            error: 'step_up_required',
            description: 'Verify your identity.',
            errors: { action: 'admin_security_action', allowed_methods: ['password', 'google_oauth'] },
          },
          { status: 403 },
        );
      }
      return Response.json(view([leaderboardRow({ enabled: true }), inkRow()]));
    });
    renderSection();
    fireEvent.click(await screen.findByRole('switch', { name: 'Community leaderboard' }));

    const modal = await screen.findByRole('dialog', { name: 'Verify your identity' });
    expect(within(modal).getByTestId('step-up-action')).toHaveTextContent('admin_security_action');
    expect(within(modal).getByTestId('step-up-return')).toHaveTextContent('/admin/settings');
    fireEvent.click(within(modal).getByRole('button', { name: 'Verify' }));

    await waitFor(() => expect(patches).toHaveLength(2));
    expect(patches[1]).toEqual({ switch: 'community_leaderboard_enabled', enabled: true });
    await waitFor(() =>
      expect(screen.getByRole('switch', { name: 'Community leaderboard' })).toBeChecked(),
    );
    expect(screen.queryByRole('dialog', { name: 'Verify your identity' })).not.toBeInTheDocument();
  });

  it('lists the missing rollout steps and the runbook on 409 leaderboard_rollout_incomplete', async () => {
    mockApi(view([leaderboardRow(), inkRow()]), () =>
      Response.json(
        {
          error: 'leaderboard_rollout_incomplete',
          description: 'Rollout incomplete.',
          errors: { missing: ['consistency_report', 'clean_consistency_report'], drift: {} },
        },
        { status: 409 },
      ),
    );
    renderSection();
    const leaderboard = await screen.findByRole('switch', { name: 'Community leaderboard' });
    fireEvent.click(leaderboard);
    const alert = await screen.findByText('Finish the rollout steps first');
    const box = alert.closest('[data-slot="alert"]') as HTMLElement;
    expect(within(box).getByText(/run a full consistency report/i)).toBeInTheDocument();
    expect(within(box).getByText(/found drift/i)).toBeInTheDocument();
    expect(within(box).getByText('docs/runbooks/community-leaderboard-rollout.md')).toBeInTheDocument();
    expect(leaderboard).not.toBeChecked();
    expect(leaderboard).toHaveAccessibleDescription(/Finish the rollout steps first/);
  });
});

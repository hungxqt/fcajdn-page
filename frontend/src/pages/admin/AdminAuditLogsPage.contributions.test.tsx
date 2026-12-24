import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { clearCsrfToken, setCsrfToken } from '@/lib/csrf';
import { resetContributionAccessForTests } from '@/hooks/useContributionAccess';
import type { AdminAuditLogView, UserView } from '@/types/api';
import { AdminAuditLogsPage } from './AdminAuditLogsPage';

vi.mock('@/hooks/useEventStream', () => ({ useEventStream: vi.fn(), useEventStreamSubscriptions: vi.fn() }));

const authUser = vi.hoisted(() => ({ current: null as UserView | null }));
vi.mock('@/components/admin/useSafeAuthUser', () => ({ useSafeAuthUser: () => authUser.current }));

const ADMIN = { id: 'admin-1', role: 'admin', name: 'Admin', email: 'admin@example.test' } as UserView;
const MEMBER_ID = '77777777-7777-4777-8777-777777777777';

const LOGS: AdminAuditLogView[] = [
  {
    id: '018f0000-0000-7000-8000-000000000201',
    action: 'policy.feature_switch_updated',
    actor: { id: '11111111-1111-4111-8111-111111111111', name: 'Lan Admin' },
    target: { type: 'policy', id: '00000000-0000-0000-0000-000000000004', display_name: 'Feature switches', exists: true },
    metadata: {},
    created_at: '2026-12-20T03:00:00Z',
  } as AdminAuditLogView,
  {
    id: '018f0000-0000-7000-8000-000000000202',
    action: 'contribution.recorded',
    actor: { id: '11111111-1111-4111-8111-111111111111', name: 'Lan Admin' },
    target: { type: 'contribution_member', id: MEMBER_ID, display_name: 'Minh Builder', exists: true },
    metadata: {},
    created_at: '2026-12-20T04:00:00Z',
  } as AdminAuditLogView,
];

function mockApi(capabilities: string[]) {
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
    const url = typeof input === 'string' ? input : input instanceof Request ? input.url : String(input);
    if (url.startsWith('/api/v1/admin/contributions/access')) {
      return Response.json({
        capabilities,
        can_view: capabilities.length > 0,
        can_manage: false,
        can_configure: false,
      });
    }
    if (url.startsWith('/api/v1/admin/audit-logs')) {
      const rows = capabilities.length > 0 ? LOGS : LOGS.slice(0, 1);
      return Response.json({
        data: rows,
        meta: { page: 1, page_size: 25, total_pages: 1, total_items: rows.length },
      });
    }
    return Response.json({}, { status: 404 });
  });
}

function renderPage() {
  return render(
    <MemoryRouter initialEntries={['/admin/audit-logs']}>
      <AdminAuditLogsPage />
    </MemoryRouter>,
  );
}

function optionLabels(select: HTMLElement): string[] {
  return within(select)
    .getAllByRole('option')
    .map((o) => o.textContent ?? '');
}

describe('AdminAuditLogsPage contribution labels and gated filters (R3-3)', () => {
  beforeEach(() => {
    setCsrfToken('test-csrf');
    resetContributionAccessForTests();
    authUser.current = ADMIN;
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearCsrfToken();
    cleanup();
    resetContributionAccessForTests();
  });

  it('hides the contribution filters from admins without a capability, but labels the switch audit', async () => {
    mockApi([]);
    renderPage();
    expect((await screen.findAllByText('Feature switch changed')).length).toBeGreaterThan(0);
    await waitFor(() =>
      expect(globalThis.fetch).toHaveBeenCalledWith('/api/v1/admin/contributions/access', expect.anything()),
    );
    const actions = optionLabels(screen.getByLabelText('Filter by action'));
    expect(actions).toContain('Feature switch changed');
    expect(actions.some((label) => label.startsWith('Contribution'))).toBe(false);
    const targets = optionLabels(screen.getByLabelText('Filter by target type'));
    expect(targets).not.toContain('Member contributions');
  });

  it('labels contribution rows, links the member target and offers the filters to capability holders', async () => {
    mockApi(['contributions.view']);
    renderPage();
    expect((await screen.findAllByText('Contribution recorded')).length).toBeGreaterThan(0);
    await waitFor(() =>
      expect(optionLabels(screen.getByLabelText('Filter by action'))).toEqual(
        expect.arrayContaining([
          'Contribution recorded',
          'Contribution points adjusted',
          'Contribution entry reversed',
          'Contribution entry replaced',
          'Contribution source credited',
          'Contributions awarded in bulk',
          'Contribution rule versioned',
          'Contributions re-scored',
        ]),
      ),
    );
    expect(optionLabels(screen.getByLabelText('Filter by target type'))).toEqual(
      expect.arrayContaining(['Member contributions', 'Contribution rule']),
    );
    const link = screen.getAllByRole('link').find((a) => a.getAttribute('href')?.includes(MEMBER_ID));
    expect(link).toHaveAttribute('href', `/admin/contributions?member=${MEMBER_ID}`);
  });
});

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import type { UserView } from '@/types/api';
import { resetContributionAccessForTests } from '@/hooks/useContributionAccess';
import { AdminSidebar } from './AdminSidebar';

const authUser = vi.hoisted(() => ({ current: null as UserView | null }));
vi.mock('@/components/admin/useSafeAuthUser', () => ({ useSafeAuthUser: () => authUser.current }));

const ADMIN = { id: 'admin-1', role: 'admin', name: 'Admin', email: 'admin@example.test' } as UserView;

function accessResponse(capabilities: string[]) {
  return Response.json({
    capabilities,
    can_view: capabilities.length > 0,
    can_manage: capabilities.includes('contributions.manage'),
    can_configure: capabilities.includes('contributions.configure'),
  });
}

function renderSidebar() {
  return render(
    <MemoryRouter initialEntries={['/admin/users']}>
      <AdminSidebar />
    </MemoryRouter>,
  );
}

describe('AdminSidebar contribution capability gating (ADR-056, R3-3)', () => {
  beforeEach(() => {
    resetContributionAccessForTests();
    authUser.current = ADMIN;
  });

  afterEach(() => {
    vi.restoreAllMocks();
    cleanup();
    resetContributionAccessForTests();
  });

  it('hides Contributions from an admin without a contribution capability', async () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(accessResponse([]));
    renderSidebar();
    await waitFor(() =>
      expect(fetchSpy).toHaveBeenCalledWith('/api/v1/admin/contributions/access', expect.anything()),
    );
    const community = screen.getByRole('region', { name: 'Community' });
    await waitFor(() => expect(within(community).getByRole('link', { name: 'Users' })).toBeInTheDocument());
    expect(within(community).queryByRole('link', { name: 'Contributions' })).not.toBeInTheDocument();
  });

  it('shows Contributions under Community for a capability holder', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(accessResponse(['contributions.view']));
    renderSidebar();
    const community = screen.getByRole('region', { name: 'Community' });
    const link = await within(community).findByRole('link', { name: 'Contributions' });
    expect(link).toHaveAttribute('href', '/admin/contributions');
  });

  it('hides Contributions when the access request fails, and never asks for non-admins', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(Response.json({ error: 'internal' }, { status: 500 }));
    const { unmount } = renderSidebar();
    const community = screen.getByRole('region', { name: 'Community' });
    await waitFor(() => expect(globalThis.fetch).toHaveBeenCalled());
    expect(within(community).queryByRole('link', { name: 'Contributions' })).not.toBeInTheDocument();
    unmount();

    vi.mocked(globalThis.fetch).mockClear();
    resetContributionAccessForTests();
    authUser.current = { ...ADMIN, role: 'user' } as UserView;
    renderSidebar();
    expect(screen.queryByRole('link', { name: 'Contributions' })).not.toBeInTheDocument();
    expect(globalThis.fetch).not.toHaveBeenCalled();
  });
});

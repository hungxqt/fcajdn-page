import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, MemoryRouter, Route, RouterProvider, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { AdminUsersPage } from '../../pages/admin/AdminUsersPage';
import { AdminUserDetailPage } from '../../pages/admin/AdminUserDetailPage';
import { clearAvatarCache } from '../../lib/avatarCache';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { AdminUserDetailView, AdminUserView } from '../../types/api';

function makeAdminMe(): AdminUserView {
  return {
    id: 'admin-1',
    email: 'admin@example.com',
    name: 'Quản Trị Viên',
    role: 'admin',
    status: 'active',
    email_verified: true,
    created_at: '2026-11-01T02:00:00Z',
    status_reason: null,
    status_changed_at: null,
    last_login_at: '2026-11-16T01:00:00Z',
    email_verified_at: '2026-11-01T02:05:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-11-01T02:05:00Z' },
    verification: {
      status: 'verified',
      method: 'email_link',
      verified_at: '2026-11-01T02:05:00Z',
    },
    avatar_version: '0',
    avatar: null,
    deactivated_at: null,
    pending_email_change: null,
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
}

function makeUnverifiedUser(overrides: Partial<AdminUserView> = {}): AdminUserView {
  return {
    id: 'user-unv',
    email: 'unverified@example.com',
    name: 'Nguyễn Chưa Xác Minh',
    role: 'user',
    status: 'active',
    email_verified: false,
    created_at: '2026-11-16T03:00:00Z',
    status_reason: null,
    status_changed_at: null,
    last_login_at: null,
    email_verified_at: null,
    email_ownership: { status: 'unproven', verified_at: null },
    verification: { status: 'unverified', method: null, verified_at: null },
    avatar_version: '0',
    avatar: null,
    deactivated_at: null,
    pending_email_change: null,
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
    ...overrides,
  };
}

function makeLegacyVerifiedUser(overrides: Partial<AdminUserView> = {}): AdminUserView {
  return {
    id: 'user-legacy',
    email: 'legacy@example.com',
    name: 'Trần Legacy',
    role: 'user',
    status: 'active',
    email_verified: true,
    created_at: '2026-10-01T03:00:00Z',
    status_reason: null,
    status_changed_at: null,
    last_login_at: '2026-11-10T03:00:00Z',
    email_verified_at: '2026-10-01T03:10:00Z',
    email_ownership: { status: 'unproven', verified_at: null },
    verification: {
      status: 'verified',
      method: null,
      verified_at: '2026-10-01T03:10:00Z',
    },
    avatar_version: '0',
    avatar: null,
    deactivated_at: null,
    pending_email_change: null,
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
    ...overrides,
  };
}

describe('v1.5 AdminUsersPage & AdminUserDetailPage (TC-AUL-04 / TC-AUL-05)', () => {
  beforeEach(() => {
    clearCsrfToken();
    clearAvatarCache();
  });

  afterEach(() => {
    clearAvatarCache();
    vi.restoreAllMocks();
  });

  it('lists all users by default, applies verification/role/status filters, shows badges & legacy method without timezone labels', async () => {
    setCsrfToken('csrf-admin');
    const adminMe = makeAdminMe();
    const unverifiedUser = makeUnverifiedUser({
      avatar_version: '1',
      avatar: {
        id: 'av-unv',
        url: '/api/v1/users/user-unv/avatar/av-unv',
        content_type: 'image/webp',
        width: 256,
        height: 256,
        size_bytes: 12000,
        updated_at: '2026-11-16T03:05:00Z',
      },
    });
    const legacyUser = makeLegacyVerifiedUser();
    const suspendedUser = makeUnverifiedUser({
      id: 'user-susp',
      email: 'susp@example.com',
      name: 'Lê Bị Khóa',
      status: 'suspended',
      status_reason: 'Vi phạm nội quy',
      status_changed_at: '2026-11-15T05:00:00Z',
    });

    const allUsers = [adminMe, unverifiedUser, legacyUser, suspendedUser];
    const requestedUrls: string[] = [];

    if (!URL.createObjectURL) {
      URL.createObjectURL = vi.fn(() => 'blob:mock-avatar-url');
    } else {
      vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:mock-avatar-url');
    }
    if (!URL.revokeObjectURL) {
      URL.revokeObjectURL = vi.fn();
    } else {
      vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
    }

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      requestedUrls.push(url);
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(adminMe), { status: 200 });
      }
      if (url === '/api/v1/users/user-unv/avatar/av-unv') {
        return new Response(new Uint8Array([1, 2, 3]), {
          status: 200,
          headers: { 'content-type': 'image/webp' },
        });
      }
      if (url.startsWith('/api/v1/admin/users?')) {
        const parsed = new URL(url, 'https://example.test');
        const ver = parsed.searchParams.get('verification');
        const st = parsed.searchParams.get('status');
        const role = parsed.searchParams.get('role');
        let filtered = [...allUsers];
        if (ver === 'verified') filtered = filtered.filter((u) => u.email_verified);
        if (ver === 'unverified') filtered = filtered.filter((u) => !u.email_verified);
        if (st) filtered = filtered.filter((u) => u.status === st);
        if (role) filtered = filtered.filter((u) => u.role === role);
        return new Response(
          JSON.stringify({
            data: filtered,
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: filtered.length },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/users']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/users" element={<AdminUsersPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Nguyễn Chưa Xác Minh')).toBeInTheDocument();
    expect(screen.getByText('Trần Legacy')).toBeInTheDocument();
    expect(screen.getByText('Lê Bị Khóa')).toBeInTheDocument();
    const legacyRow = screen.getByText('Trần Legacy').closest('tr')!;
    const verifiedBadge = within(legacyRow).getByText('Verified').closest('[data-slot="badge"]');
    expect(verifiedBadge).toHaveAttribute('title', 'Unknown (legacy data) · 10/01/2026, 10:10 AM');
    expect(within(legacyRow).queryByText(/Unknown \(legacy data\)/i)).not.toBeInTheDocument();
    const created = within(legacyRow).getByText('10/01/2026');
    expect(created).toHaveAttribute('title', '10/01/2026, 10:00 AM');
    expect(created).toHaveAttribute('datetime', legacyUser.created_at);
    expect(created.closest('td')).toHaveClass('whitespace-nowrap');
    const details = within(legacyRow).getByRole('button', { name: 'Details' });
    const profile = within(legacyRow).getByRole('link', { name: 'Profile' });
    expect(profile).toHaveAttribute('href', '/admin/users/user-legacy');
    expect(details.parentElement).toContainElement(profile);
    expect(details.parentElement).toHaveClass('flex-nowrap');

    // Default filter is 'all' (omitted from query string) and shows all 4 accounts.
    expect(
      requestedUrls.some((u) => u.startsWith('/api/v1/admin/users?') && !u.includes('verification=')),
    ).toBe(true);
    expect(screen.getByText(/Total:/i)).toHaveTextContent('Total: 4 accounts');

    // Mobile-ready data-label attributes & no hover-only action buttons.
    const tableBody = document.querySelector('tbody')!;
    expect(within(tableBody).getAllByText('Verified').length).toBeGreaterThanOrEqual(1);
    expect(tableBody.querySelector('td[data-label="Account verification"]')).not.toBeNull();

    // Contextual verify button ONLY appears for unverified non-self rows (2 rows).
    expect(screen.getAllByRole('button', { name: 'Verify account' })).toHaveLength(2);

    // Date presentation never leaks raw timezone identifiers.
    const bodyText = document.body.textContent ?? '';
    expect(bodyText).not.toMatch(/Asia\/Ho_Chi_Minh|\bUTC\b|GMT\+7|\bICT\b/);

    // Filter by unverified + suspended.
    fireEvent.change(screen.getByLabelText('Filter by verification'), { target: { value: 'unverified' } });
    await waitFor(() => {
      expect(requestedUrls.some((u) => u.includes('verification=unverified'))).toBe(true);
    });
    expect(screen.queryByText('Trần Legacy')).not.toBeInTheDocument();
    expect(screen.getByText('Nguyễn Chưa Xác Minh')).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText('Filter by status'), { target: { value: 'suspended' } });
    await waitFor(() => {
      expect(
        requestedUrls.some(
          (u) => u.includes('verification=unverified') && u.includes('status=suspended'),
        ),
      ).toBe(true);
    });
    expect(screen.queryByText('Nguyễn Chưa Xác Minh')).not.toBeInTheDocument();
    expect(screen.getByText('Lê Bị Khóa')).toBeInTheDocument();

    // Reset back to all.
    fireEvent.change(screen.getByLabelText('Filter by verification'), { target: { value: 'all' } });
    fireEvent.change(screen.getByLabelText('Filter by status'), { target: { value: 'all' } });
    await waitFor(() => {
      expect(screen.getByText('Trần Legacy')).toBeInTheDocument();
    });
  });

  it('applies search from page two, recovers after reload and restores history', async () => {
    const person = makeUnverifiedUser();
    const list = vi.fn((params: URLSearchParams) => {
      const page = Number(params.get('page'));
      const data = params.has('q') ? [] : [person];
      return Response.json({ data, meta: { page, page_size: 20, total_pages: data.length ? 2 : 0, total_items: data.length ? 22 : 0 } });
    });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = new URL(String(input), 'http://localhost');
      if (url.pathname === '/api/v1/me') return Response.json(makeAdminMe());
      if (url.pathname === '/api/v1/admin/users') return list(url.searchParams);
      return Response.json({}, { status: 404 });
    });
    const router = createMemoryRouter([{
      path: '/admin/users',
      element: <AuthProvider><AdminUsersPage /></AuthProvider>,
    }], { initialEntries: ['/admin/users?page=2'] });
    const user = userEvent.setup();
    render(<RouterProvider router={router} />);
    await screen.findByRole('group', { name: 'Top pagination, page 2 of 2' });
    const search = screen.getByRole('searchbox', { name: 'Search' });
    await user.type(search, 'missing{Enter}');
    expect(await screen.findByText('No matching users.')).toBeVisible();
    expect(list.mock.lastCall?.[0].get('page')).toBe('1');
    expect(screen.getByText('1 filter applied')).toBeVisible();
    await act(() => router.navigate(-1));
    expect(await screen.findByRole('group', { name: 'Top pagination, page 2 of 2' })).toBeVisible();
    expect(search).toHaveValue('');
    list.mockImplementationOnce(() => Response.json({}, { status: 400 }));
    await user.type(search, 'missing{Enter}');
    await user.click(await screen.findByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('No matching users.')).toBeVisible();
    await user.click(screen.getByRole('button', { name: 'Clear filters' }));
    await screen.findByRole('group', { name: 'Top pagination, page 1 of 2' });
    expect(screen.getByText('0 filters applied')).toBeVisible();
    expect(list.mock.lastCall?.[0].get('q')).toBeNull();
  });

  it('hides users from the previous page or sort during a failure and retries the active URL', async () => {
    let fail: (response: Response) => void = () => {};
    const delayedFailure = new Promise<Response>((resolve) => { fail = resolve; });
    let failPageTwo = true;
    let failOldest = true;
    const list = vi.fn(async (params: URLSearchParams) => {
      const page = Number(params.get('page'));
      const sort = params.get('sort');
      if (page === 2 && failPageTwo) {
        failPageTwo = false;
        return delayedFailure;
      }
      if (sort === 'created_at' && failOldest) {
        failOldest = false;
        return Response.json({}, { status: 400 });
      }
      const person = makeUnverifiedUser({ name: sort === 'created_at' ? 'Oldest listing' : 'Newest page ' + page });
      return Response.json({ data: [person], meta: { page, page_size: 20, total_pages: 2, total_items: 22 } });
    });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = new URL(String(input), 'http://localhost');
      if (url.pathname === '/api/v1/me') return Response.json(makeAdminMe());
      if (url.pathname === '/api/v1/admin/users') return list(url.searchParams);
      return Response.json({}, { status: 404 });
    });
    const router = createMemoryRouter([{
      path: '/admin/users',
      element: <AuthProvider><AdminUsersPage /></AuthProvider>,
    }], { initialEntries: ['/admin/users?status=active'] });
    const user = userEvent.setup();
    render(<RouterProvider router={router} />);
    await screen.findByRole('link', { name: 'Newest page 1' });
    const heading = screen.getByRole('heading', { name: 'Manage users' });
    const pageOne = screen.getByRole('group', { name: 'Top pagination, page 1 of 2' });

    await user.click(within(pageOne).getByRole('button', { name: 'Next' }));
    expect(heading).toHaveFocus();
    expect(router.state.location.search).toBe('?status=active&page=2');
    expect(await screen.findByText('Loading users...')).toBeVisible();
    expect(screen.queryByRole('link', { name: 'Newest page 1' })).not.toBeInTheDocument();
    await act(() => fail(Response.json({}, { status: 400 })));
    const retry = await screen.findByRole('button', { name: 'Try again' });
    expect(screen.queryByRole('button', { name: 'Verify account' })).not.toBeInTheDocument();
    await user.click(retry);
    expect(heading).toHaveFocus();
    expect(await screen.findByRole('link', { name: 'Newest page 2' })).toBeVisible();
    expect(list.mock.lastCall?.[0].get('page')).toBe('2');

    await act(() => router.navigate(-1));
    expect(await screen.findByRole('link', { name: 'Newest page 1' })).toBeVisible();
    const sort = screen.getByRole('combobox', { name: 'Sort users' });
    await user.selectOptions(sort, 'created_at');
    expect(await screen.findByRole('button', { name: 'Try again' })).toBeVisible();
    expect(sort).toHaveFocus();
    expect(screen.queryByRole('link', { name: 'Newest page 1' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('link', { name: 'Oldest listing' })).toBeVisible();
    expect(list.mock.lastCall?.[0].get('sort')).toBe('created_at');
    expect(list.mock.lastCall?.[0].get('page')).toBe('1');
  });

  it('opens accessible confirmation dialog with suspended notice, validates reason, verifies in-place, and clamps page', async () => {
    setCsrfToken('csrf-admin');
    const adminMe = makeAdminMe();
    const suspUnverified = makeUnverifiedUser({
      id: 'user-susp-unv',
      email: 'susp-unv@example.com',
      name: 'Phạm Bị Khóa',
      status: 'suspended',
      status_reason: 'Spam tài khoản',
    });

    let verifiedOnServer = false;
    const postBodies: unknown[] = [];
    const listQueries: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(adminMe), { status: 200 });
      }
      if (url.startsWith('/api/v1/admin/users?')) {
        listQueries.push(url);
        const parsed = new URL(url, 'https://example.test');
        const ver = parsed.searchParams.get('verification');
        const pageNum = Number(parsed.searchParams.get('page') ?? '1');

        if (ver === 'unverified') {
          if (verifiedOnServer) {
            return new Response(
              JSON.stringify({
                data: pageNum === 1 ? [makeUnverifiedUser({ id: 'u-p1', name: 'Trang Một' })] : [],
                meta: { page: pageNum, page_size: 20, total_pages: 1, total_items: 20 },
              }),
              { status: 200 },
            );
          }
          const rows =
            pageNum === 2
              ? [suspUnverified]
              : Array.from({ length: 20 }, (_, i) =>
                  makeUnverifiedUser({ id: `u-${i}`, name: `Người dùng ${i}` }),
                );
          return new Response(
            JSON.stringify({
              data: rows,
              meta: { page: pageNum, page_size: 20, total_pages: 2, total_items: 21 },
            }),
            { status: 200 },
          );
        }

        const currentSusp = verifiedOnServer
          ? {
              ...suspUnverified,
              email_verified: true,
              email_verified_at: '2026-11-16T05:00:00Z',
              verification: {
                status: 'verified' as const,
                method: 'admin_manual' as const,
                verified_at: '2026-11-16T05:00:00Z',
              },
            }
          : suspUnverified;
        return new Response(
          JSON.stringify({
            data: [adminMe, currentSusp],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 2 },
          }),
          { status: 200 },
        );
      }
      if (
        url === '/api/v1/admin/users/user-susp-unv/verify-account' &&
        init?.method === 'POST'
      ) {
        postBodies.push(JSON.parse(String(init.body ?? '{}')));
        verifiedOnServer = true;
        return new Response(
          JSON.stringify({
            ...suspUnverified,
            email_verified: true,
            email_verified_at: '2026-11-16T05:00:00Z',
            verification: {
              status: 'verified',
              method: 'admin_manual',
              verified_at: '2026-11-16T05:00:00Z',
            },
            verification_audit: {
              id: 'audit-1',
              actor_user_id: adminMe.id,
              method: 'admin_manual',
              source: 'admin_manual',
              verified_at: '2026-11-16T05:00:00Z',
              reason: 'Đối chiếu qua hỗ trợ',
            },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/users']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/users" element={<AdminUsersPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    // Filter unverified & move to page 2 (only 1 item on page 2).
    await screen.findByText('Phạm Bị Khóa');
    fireEvent.change(screen.getByLabelText('Filter by verification'), { target: { value: 'unverified' } });
    await waitFor(() => {
      expect(screen.getAllByText(/Page 1 of 2/i)).toHaveLength(2);
    });
    const [top, bottom] = screen.getAllByRole('navigation', { name: 'Pagination' });
    const userTable = screen.getByRole('table');
    expect(top.compareDocumentPosition(userTable) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(userTable.compareDocumentPosition(bottom) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    const scroll = vi.fn();
    const originalScroll = HTMLElement.prototype.scrollIntoView;
    HTMLElement.prototype.scrollIntoView = scroll;
    try {
      fireEvent.click(within(bottom).getByRole('button', { name: 'Next' }));
      const topTarget = await screen.findByRole('group', { name: 'Top pagination, page 2 of 2' });
      const [, newBottom] = screen.getAllByRole('navigation', { name: 'Pagination' });
      expect(newBottom).toHaveTextContent('Page 2 of 2');
      expect(topTarget).toHaveFocus();
      expect(scroll).toHaveBeenCalledWith({ block: 'start' });
    } finally {
      HTMLElement.prototype.scrollIntoView = originalScroll;
    }

    const verifyTrigger = screen.getByRole('button', { name: 'Verify account' });
    fireEvent.click(verifyTrigger);

    const dialog = await screen.findByRole('dialog');
    expect(dialog.tagName).toBe('DIALOG');
    expect(dialog).toHaveAttribute('open');
    expect(dialog).toHaveAttribute('aria-labelledby', 'verify-account-modal-title');
    expect(dialog).toHaveAttribute('aria-describedby', 'verify-account-modal-desc');

    // Shows target identity, scope warning, and suspended notice.
    expect(within(dialog).getByText('Phạm Bị Khóa')).toBeInTheDocument();
    expect(within(dialog).getByText('susp-unv@example.com')).toBeInTheDocument();
    expect(
      within(dialog).getByText(
        /Admin verification confirms the account only\. It does not prove email ownership or approve event registration\./i,
      ),
    ).toBeInTheDocument();
    expect(within(dialog).getByText(/Account is suspended/i)).toBeInTheDocument();
    expect(within(dialog).getByText(/cannot sign in after verification/i)).toBeInTheDocument();

    // Cancel via Escape restores focus and does NOT call POST.
    fireEvent.keyDown(window, { key: 'Escape' });
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    });
    expect(postBodies).toHaveLength(0);
    await waitFor(() => {
      expect(document.activeElement).toBe(verifyTrigger);
    });

    // Re-open, test over-1000-char reason validation, then valid submit.
    fireEvent.click(verifyTrigger);
    const activeDialog = await screen.findByRole('dialog');
    const reasonBox = within(activeDialog).getByLabelText(/Verification reason/i);

    fireEvent.change(reasonBox, { target: { value: 'a'.repeat(1001) } });
    fireEvent.click(within(activeDialog).getByRole('button', { name: 'Confirm verification' }));
    expect(within(activeDialog).getByText(/no more than 1000 characters/i)).toBeInTheDocument();
    expect(postBodies).toHaveLength(0);

    fireEvent.change(reasonBox, { target: { value: '  Đối chiếu qua hỗ trợ  ' } });
    fireEvent.click(within(activeDialog).getByRole('button', { name: 'Confirm verification' }));

    await waitFor(() => {
      expect(postBodies).toEqual([
        { confirm: true, reason: 'Đối chiếu qua hỗ trợ' },
      ]);
    });

    // Page clamps down from 2 to 1 and fetches page=1 after page 2 becomes empty!
    await waitFor(() => {
      expect(screen.getByText('Trang Một')).toBeInTheDocument();
    });
    expect(listQueries.some((q) => q.includes('page=1') && q.includes('verification=unverified'))).toBe(
      true,
    );
    expect(screen.getByText(/Total:/i)).toHaveTextContent('Total: 20 accounts');
    // Row disappeared -> focus moved to list heading (not lost to document.body).
    await waitFor(() => {
      expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1 }));
    });
  });

  it('prevents a stale same-page refresh from overwriting a newer verify mutation', async () => {
    setCsrfToken('csrf-admin');
    const adminMe = makeAdminMe();
    const target = makeUnverifiedUser({ id: 'u-race', name: 'Trần Đua Lệnh' });

    let releaseStaleList!: (res: Response) => void;
    let listCallCount = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(adminMe), { status: 200 });
      }
      if (url.startsWith('/api/v1/admin/users?')) {
        listCallCount += 1;
        if (listCallCount === 1) {
          return new Response(
            JSON.stringify({
              data: [target],
              meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
            }),
            { status: 200 },
          );
        }
        if (listCallCount === 2) {
          return new Promise<Response>((resolve) => {
            releaseStaleList = resolve;
          });
        }
        return new Response(
          JSON.stringify({
            data: [
              {
                ...target,
                email_verified: true,
                email_verified_at: '2026-11-16T06:00:00Z',
                verification: {
                  status: 'verified',
                  method: 'admin_manual',
                  verified_at: '2026-11-16T06:00:00Z',
                },
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/users/u-race/role' && init?.method === 'PATCH') {
        return Response.json({ ...target, role: 'admin' });
      }
      if (url === '/api/v1/admin/users/u-race/verify-account' && init?.method === 'POST') {
        return new Response(
          JSON.stringify({
            ...target,
            email_verified: true,
            email_verified_at: '2026-11-16T06:00:00Z',
            verification: {
              status: 'verified',
              method: 'admin_manual',
              verified_at: '2026-11-16T06:00:00Z',
            },
            verification_audit: {
              id: 'aud-race',
              actor_user_id: adminMe.id,
              method: 'admin_manual',
              source: 'admin_manual',
              verified_at: '2026-11-16T06:00:00Z',
              reason: null,
            },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/users']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/users" element={<AdminUsersPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    await screen.findByText('Trần Đua Lệnh');
    // A role change refreshes the same page while its rows remain actionable.
    fireEvent.change(screen.getByLabelText('Role for Trần Đua Lệnh'), { target: { value: 'admin' } });
    await waitFor(() => {
      expect(listCallCount).toBe(2);
    });

    // While the old GET is still pending, verify the user.
    fireEvent.click(screen.getByRole('button', { name: 'Verify account' }));
    const dialog = await screen.findByRole('dialog');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm verification' }));

    await waitFor(() => {
      expect(screen.getByText(/Verified account for Trần Đua Lệnh/i)).toBeInTheDocument();
    });

    // Now resolve the stale GET with old unverified data: it MUST NOT overwrite verified state!
    await act(async () => {
      releaseStaleList(
        new Response(
          JSON.stringify({
            data: [target],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
          }),
          { status: 200 },
        ),
      );
    });

    expect(screen.queryByRole('button', { name: 'Verify account' })).not.toBeInTheDocument();
    const tbody = document.querySelector('tbody')!;
    expect(within(tbody).getByText('Verified')).toBeInTheDocument();
  });

  it('closes dialog and refreshes permissions on 403 error during verify without faking success', async () => {
    setCsrfToken('csrf-admin');
    const adminMe = makeAdminMe();
    const target = makeUnverifiedUser({ id: 'u-err', name: 'Hoàng Lỗi Quyền' });
    let meCalls = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        meCalls += 1;
        const role = meCalls >= 2 ? 'user' : 'admin';
        return new Response(JSON.stringify({ ...adminMe, role }), { status: 200 });
      }
      if (url.startsWith('/api/v1/admin/users?')) {
        return new Response(
          JSON.stringify({
            data: [target],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/users/u-err/verify-account' && init?.method === 'POST') {
        return new Response(
          JSON.stringify({
            error: 'forbidden',
            description: 'You do not have permission to perform this action.',
          }),
          { status: 403 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/users']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/users" element={<AdminUsersPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    await screen.findByText('Hoàng Lỗi Quyền');
    fireEvent.click(screen.getByRole('button', { name: 'Verify account' }));
    const dialog = await screen.findByRole('dialog');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm verification' }));

    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    });
    expect(screen.getByText('You do not have permission to do this.')).toBeInTheDocument();
    expect(meCalls).toBeGreaterThanOrEqual(2);
    expect(screen.queryByText(/Verified account for/i)).not.toBeInTheDocument();
  });

  it('keeps dialog open with friendly error on 503 and traps keyboard focus inside dialog', async () => {
    setCsrfToken('csrf-admin');
    const adminMe = makeAdminMe();
    const target = makeUnverifiedUser({ id: 'u-503', name: 'Đặng Tạm Bận' });

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(adminMe), { status: 200 });
      }
      if (url.startsWith('/api/v1/admin/users?')) {
        return new Response(
          JSON.stringify({
            data: [target],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/users/u-503/verify-account' && init?.method === 'POST') {
        return new Response(
          JSON.stringify({
            error: 'service_unavailable',
            description: 'Service temporarily unavailable.',
          }),
          { status: 503, headers: { 'retry-after': '0' } },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/users']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/users" element={<AdminUsersPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    await screen.findByText('Đặng Tạm Bận');
    fireEvent.click(screen.getByRole('button', { name: 'Verify account' }));
    const dialog = await screen.findByRole('dialog');

    const closeBtn = within(dialog).getByRole('button', {
      name: 'Close verify account dialog',
    });
    const confirmBtn = within(dialog).getByRole('button', { name: 'Confirm verification' });

    // Tab wrap from last focusable element back to first, and Shift+Tab back to last.
    confirmBtn.focus();
    fireEvent.keyDown(window, { key: 'Tab' });
    expect(document.activeElement).toBe(closeBtn);
    fireEvent.keyDown(window, { key: 'Tab', shiftKey: true });
    expect(document.activeElement).toBe(confirmBtn);

    fireEvent.click(confirmBtn);
    await waitFor(() => {
      expect(
        within(dialog).getByText('The service is temporarily unavailable. Try again shortly.'),
      ).toBeInTheDocument();
    });
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(screen.queryByText(/Verified account for/i)).not.toBeInTheDocument();
  });

  it('renders AdminUserDetailPage with read-only avatar, audits, legacy fallback, and in-place manual verify', async () => {
    setCsrfToken('csrf-admin');
    const adminMe = makeAdminMe();
    const baseDetail: AdminUserDetailView = {
      id: 'user-det-1',
      email: 'detail@example.com',
      name: 'Đỗ Chi Tiết',
      role: 'user',
      status: 'active',
      email_verified: false,
      created_at: '2026-11-16T03:00:00Z',
      status_reason: null,
      status_changed_at: null,
      last_login_at: null,
      email_verified_at: null,
      email_ownership: { status: 'unproven', verified_at: null },
      verification: { status: 'unverified', method: null, verified_at: null },
      avatar_version: '0',
      avatar: null,
      deactivated_at: null,
      pending_email_change: null,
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
      registration_count: 3,
      pending_application_count: 1,
      speaker_submission_count: 2,
      verification_audit: null,
      ownership_audit: null,
      attendance_summary: {
        checked_in_attendee_count: 0,
        checked_in_speaker_count: 0,
        tracked_completed_registered_count: 0,
        no_show_count: 0,
        cancelled_after_approval: 0,
        admin_revoked: 0,
        last_checked_in_at: null,
      },
    };

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(adminMe), { status: 200 });
      }
      if (
        url === '/api/v1/admin/users/user-det-1/attendance?outcome=all&page=1&page_size=20'
        || url === '/api/v1/admin/users/user-det-1/registrations?page=1&page_size=20'
      ) {
        return Response.json({
          data: [],
          meta: { page: 1, page_size: 20, total_items: 0, total_pages: 0 },
        });
      }
      if (url === '/api/v1/admin/users/user-det-1' && (!init?.method || init.method === 'GET')) {
        return new Response(JSON.stringify(baseDetail), { status: 200 });
      }
      if (url === '/api/v1/admin/users/user-det-1/verify-account' && init?.method === 'POST') {
        return new Response(
          JSON.stringify({
            ...baseDetail,
            email_verified: true,
            email_verified_at: '2026-11-16T07:00:00Z',
            verification: {
              status: 'verified',
              method: 'admin_manual',
              verified_at: '2026-11-16T07:00:00Z',
            },
            verification_audit: {
              id: 'audit-det-1',
              actor_user_id: adminMe.id,
              method: 'admin_manual',
              source: 'admin_manual',
              verified_at: '2026-11-16T07:00:00Z',
              reason: 'Xác nhận trực tiếp tại bàn đón tiếp',
            },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/users/user-det-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/users/:userId" element={<AdminUserDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Đỗ Chi Tiết')).toBeInTheDocument();
    expect(screen.getByText('Email ownership not verified')).toBeInTheDocument();
    // Read-only avatar: no file input or avatar edit/delete buttons exist on admin detail page.
    expect(document.querySelector('input[type="file"]')).toBeNull();
    expect(screen.queryByRole('button', { name: /Delete photo/i })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Replace photo/i })).not.toBeInTheDocument();

    // Participation counts shown.
    expect(screen.getByText('3')).toBeInTheDocument();
    expect(screen.getByText('1')).toBeInTheDocument();
    expect(screen.getByText('2')).toBeInTheDocument();

    // Verify account in-place.
    const verifyBtns = screen.getAllByRole('button', { name: 'Verify account' });
    fireEvent.click(verifyBtns[0]);
    const dialog = await screen.findByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText(/Verification reason/i), {
      target: { value: 'Xác nhận trực tiếp tại bàn đón tiếp' },
    });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm verification' }));

    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    });
    expect(screen.getByText(/Verified account for Đỗ Chi Tiết/i)).toBeInTheDocument();
    expect(screen.getByText('Xác nhận trực tiếp tại bàn đón tiếp')).toBeInTheDocument();
    expect(screen.getByText(adminMe.id)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Verify account' })).not.toBeInTheDocument();
    // Email ownership stays unproven after manual verification.
    expect(screen.getByText('Email ownership not verified')).toBeInTheDocument();

    // Date presentation has no raw timezone labels.
    const detailText = document.body.textContent ?? '';
    expect(detailText).not.toMatch(/Asia\/Ho_Chi_Minh|\bUTC\b|GMT\+7|\bICT\b/);
  });

  it('displays legacy unknown verification label when method is null and audit is null on detail page', async () => {
    setCsrfToken('csrf-admin');
    const adminMe = makeAdminMe();
    const legacyDetail: AdminUserDetailView = {
      ...makeLegacyVerifiedUser(),
      registration_count: 0,
      pending_application_count: 0,
      speaker_submission_count: 0,
      verification_audit: null,
      ownership_audit: null,
      attendance_summary: {
        checked_in_attendee_count: 0,
        checked_in_speaker_count: 0,
        tracked_completed_registered_count: 0,
        no_show_count: 0,
        cancelled_after_approval: 0,
        admin_revoked: 0,
        last_checked_in_at: null,
      },
    };

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(adminMe), { status: 200 });
      }
      if (
        url === '/api/v1/admin/users/user-legacy/attendance?outcome=all&page=1&page_size=20'
        || url === '/api/v1/admin/users/user-legacy/registrations?page=1&page_size=20'
      ) {
        return Response.json({
          data: [],
          meta: { page: 1, page_size: 20, total_items: 0, total_pages: 0 },
        });
      }
      if (url === '/api/v1/admin/users/user-legacy') {
        return new Response(JSON.stringify(legacyDetail), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/users/user-legacy']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/users/:userId" element={<AdminUserDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Trần Legacy')).toBeInTheDocument();
    expect(screen.getAllByText('Unknown (legacy data)').length).toBeGreaterThanOrEqual(
      1,
    );
    expect(screen.queryByRole('button', { name: 'Verify account' })).not.toBeInTheDocument();
  });
});

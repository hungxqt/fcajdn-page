import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, useLocation } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { ResourceFacetsView, ResourceLibraryItemView } from '../../types/api';
import { ResourceLibraryPage } from './ResourceLibraryPage';

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function makeItem(overrides: Partial<ResourceLibraryItemView> = {}): ResourceLibraryItemView {
  return {
    id: 'res-1',
    source_kind: 'community_resource',
    resource_kind: 'guide',
    title: 'Tài liệu Bảo mật AWS Lambda',
    description: 'Best practices for IAM roles and VPC isolation.',
    url: 'https://docs.aws.amazon.com/lambda',
    slide_download_path: null,
    slide_access_tier: null,
    can_download: true,
    tags: ['security', 'serverless'],
    event: {
      id: 'ev-1',
      title: 'Serverless Da Nang Night',
      starts_at: '2026-10-10T02:00:00Z',
    },
    series: {
      id: 'ser-1',
      slug: 'cloud-da-nang',
      title: 'Cloud Da Nang',
    },
    speaker: null,
    is_featured: true,
    health_status: 'healthy',
    access_count: 12,
    published_at: '2026-10-10T06:00:00Z',
    ...overrides,
  };
}

const FACETS: ResourceFacetsView = {
  kinds: [
    { kind: 'guide', count: 2 },
    { kind: 'slide', count: 2 },
    { kind: 'recap', count: 1 },
  ],
  tags: [
    { tag: 'security', label: 'security', count: 3 },
    { tag: 'serverless', label: 'serverless', count: 2 },
  ],
  series: [{ id: 'ser-1', slug: 'cloud-da-nang', title: 'Cloud Da Nang', count: 3 }],
  events: [
    {
      id: 'ev-1',
      title: 'Serverless Da Nang Night',
      starts_at: '2026-10-10T02:00:00Z',
      count: 3,
    },
  ],
};

function LocationProbe() {
  const loc = useLocation();
  return <div data-testid="location-search">{loc.search}</div>;
}

describe('ResourceLibraryPage', () => {
  beforeEach(() => {
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  it('renders federated items, filters via Vietnamese search & pills, tracks clicks, and prompts guests to sign in on locked slides', async () => {
    const curatedItem = makeItem();
    const lockedSlide = makeItem({
      id: 'sub-part-1',
      source_kind: 'speaker_slide',
      resource_kind: 'slide',
      title: 'Zero Trust IAM Slides',
      url: null,
      slide_download_path: '/api/v1/resources/slides/sub-part-1/download',
      slide_access_tier: 'participant_only',
      can_download: false,
      is_featured: false,
      speaker: { id: 'spk-1', name: 'Lê Minh', public_profile_url: '/speakers/spk-1' },
    });
    const publicSlide = makeItem({
      id: 'sub-open-1',
      source_kind: 'speaker_slide',
      resource_kind: 'slide',
      title: 'Open Rust Async Slides',
      url: null,
      slide_download_path: '/api/v1/resources/slides/sub-open-1/download',
      slide_access_tier: 'public_after_event',
      can_download: true,
      is_featured: false,
      health_status: 'outdated',
      speaker: { id: 'spk-2', name: 'Nguyễn An', public_profile_url: '/speakers/spk-2' },
    });
    const allItems = [curatedItem, lockedSlide, publicSlide];
    const requestedUrls: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      requestedUrls.push(`${method} ${url}`);

      if (url === '/api/v1/auth/csrf') {
        return jsonResponse({ csrf_token: 'guest-csrf-token' });
      }
      if (url === '/api/v1/resources/facets') {
        return jsonResponse(FACETS);
      }
      if (url.startsWith('/api/v1/resources/slides/sub-open-1/download')) {
        return jsonResponse({
          url: 'https://cdn.example.test/open-rust.pdf',
          download_url: 'https://cdn.example.test/open-rust.pdf',
          expires_at: '2026-12-06T12:00:00Z',
        });
      }
      if (url === '/api/v1/resources/community_resource/res-1/track' && method === 'POST') {
        return jsonResponse({
          source_kind: 'community_resource',
          id: 'res-1',
          access_count: 13,
        });
      }
      if (url.startsWith('/api/v1/resources')) {
        const parsed = new URL(url, 'http://localhost');
        const kind = parsed.searchParams.get('kind');
        const q = parsed.searchParams.get('q')?.toLowerCase() ?? '';
        const filtered = allItems.filter((item) => {
          if (kind && item.resource_kind !== kind) return false;
          if (q && !item.title.toLowerCase().includes(q)) return false;
          return true;
        });
        return jsonResponse({
          data: filtered,
          meta: {
            page: 1,
            page_size: 24,
            total_items: filtered.length,
            total_pages: filtered.length > 0 ? 1 : 0,
          },
        });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    vi.spyOn(window, 'open').mockImplementation(() => null);

    const { container } = render(
      <MemoryRouter initialEntries={['/resources']}>
        <AuthProvider>
          <ResourceLibraryPage />
          <LocationProbe />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Tài liệu Bảo mật AWS Lambda')).toBeInTheDocument();
    expect(screen.getByText('Zero Trust IAM Slides')).toBeInTheDocument();
    expect(screen.getByText('Open Rust Async Slides')).toBeInTheDocument();
    expect(screen.getByText('Sign in for participant slides')).toHaveAttribute(
      'href',
      expect.stringContaining('/login?next='),
    );
    expect(screen.getByText(/reference an older AWS interface/i)).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();

    // Track resource link click
    fireEvent.click(screen.getByRole('link', { name: /Open resource/i }));
    await waitFor(() => {
      expect(requestedUrls).toContain('POST /api/v1/resources/community_resource/res-1/track');
    });
    expect(screen.getByText('13 views')).toBeInTheDocument();

    // Download public slide -> calls download endpoint & bumps view count
    fireEvent.click(screen.getByRole('button', { name: /Download slides/i }));
    await waitFor(() => {
      expect(requestedUrls.some((u) => u.includes('/api/v1/resources/slides/sub-open-1/download'))).toBe(
        true,
      );
    });

    // Search with Vietnamese query syncs URL query parameter
    const searchInput = screen.getByLabelText('Search resources');
    fireEvent.change(searchInput, { target: { value: 'bảo mật' } });
    fireEvent.click(screen.getByRole('button', { name: 'Search' }));

    await waitFor(() => {
      expect(screen.getByTestId('location-search').textContent).toContain('q=b%E1%BA%A3o+m%E1%BA%ADt');
    });
    expect(screen.getByText('Tài liệu Bảo mật AWS Lambda')).toBeInTheDocument();
    expect(screen.queryByText('Zero Trust IAM Slides')).not.toBeInTheDocument();

    // Guest report dialog prompts login instead of submitting
    fireEvent.click(
      screen.getByRole('button', { name: 'Report issue for Tài liệu Bảo mật AWS Lambda' }),
    );
    const dialog = await screen.findByRole('dialog', { name: 'Report resource issue' });
    expect(within(dialog).getByRole('link', { name: 'Sign in to report' })).toBeInTheDocument();
  });

  it('keeps Recordings selected after focus leaves the kind filter', async () => {
    const recording = makeItem({ resource_kind: 'recording', title: 'Cloud workshop recording' });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = new URL(String(input), 'http://localhost');
      if (url.pathname === '/api/v1/resources/facets') {
        return jsonResponse({ ...FACETS, kinds: [{ kind: 'recording', count: 1 }] });
      }
      if (url.pathname === '/api/v1/resources') {
        return jsonResponse({
          data: [recording],
          meta: { page: 1, page_size: 24, total_items: 1, total_pages: 1 },
        });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    render(
      <MemoryRouter initialEntries={['/resources']}>
        <AuthProvider>
          <ResourceLibraryPage />
          <LocationProbe />
        </AuthProvider>
      </MemoryRouter>,
    );

    const kinds = within(screen.getByRole('group', { name: 'Filter by resource kind' }));
    const recordings = await kinds.findByRole('button', { name: /^Recordings/ });
    recordings.focus();
    fireEvent.click(recordings);
    const search = screen.getByRole('searchbox', { name: 'Search resources' });
    search.focus();

    expect(search).toHaveFocus();
    expect(recordings).toHaveAttribute('aria-pressed', 'true');
    expect(kinds.getByRole('button', { name: 'All' })).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getByTestId('location-search')).toHaveTextContent('kind=recording');
    expect(await screen.findByText(recording.title)).toBeInTheDocument();
  });

  it('submits broken-link reports for authenticated users and surfaces 409 duplicate errors cleanly', async () => {
    setCsrfToken('csrf-member-res');
    const curatedItem = makeItem();
    let submitted = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';

      if (url === '/api/v1/me') {
        return jsonResponse({
          id: 'u-1',
          email: 'member@example.test',
          name: 'Verified Member',
          role: 'user',
          status: 'active',
          email_verified: true,
          created_at: '2026-01-01T00:00:00Z',
        });
      }
      if (url === '/api/v1/auth/csrf') {
        return jsonResponse({ csrf_token: 'guest-csrf-token' });
      }
      if (url === '/api/v1/resources/facets') {
        return jsonResponse(FACETS);
      }
      if (url.startsWith('/api/v1/resources') && method === 'GET') {
        return jsonResponse({
          data: [curatedItem],
          meta: { page: 1, page_size: 24, total_items: 1, total_pages: 1 },
        });
      }
      if (url === '/api/v1/resources/reports' && method === 'POST') {
        submitted += 1;
        if (submitted === 1) {
          return jsonResponse(
            {
              id: 'rep-1',
              source_kind: 'community_resource',
              target_pid: 'res-1',
              reason: 'broken_link',
              status: 'open',
              created_at: '2026-12-06T06:00:00Z',
            },
            201,
          );
        }
        return jsonResponse(
          { error: 'duplicate_open_report', description: 'You already have an open report.' },
          409,
        );
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    render(
      <MemoryRouter initialEntries={['/resources']}>
        <AuthProvider>
          <ResourceLibraryPage />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Tài liệu Bảo mật AWS Lambda')).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole('button', { name: 'Report issue for Tài liệu Bảo mật AWS Lambda' }),
    );
    const dialog = await screen.findByRole('dialog', { name: 'Report resource issue' });
    fireEvent.change(within(dialog).getByLabelText(/Additional details/i), {
      target: { value: 'Returns 404 today' },
    });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Submit report' }));

    expect(await screen.findByText(/Thanks for flagging/i)).toBeInTheDocument();

    // Second report surfaces duplicate error inline inside the modal
    fireEvent.click(
      screen.getByRole('button', { name: 'Report issue for Tài liệu Bảo mật AWS Lambda' }),
    );
    const dialog2 = await screen.findByRole('dialog', { name: 'Report resource issue' });
    fireEvent.click(within(dialog2).getByRole('button', { name: 'Submit report' }));
    expect(
      await within(dialog2).findByText(/You already have an open report for this resource\./i),
    ).toBeInTheDocument();
  });
});

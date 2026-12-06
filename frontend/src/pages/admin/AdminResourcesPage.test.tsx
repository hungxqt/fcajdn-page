import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { AdminCuratedResourceView, AdminResourceReportView } from '../../types/api';
import { AdminResourcesPage } from './AdminResourcesPage';

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function makeResource(
  overrides: Partial<AdminCuratedResourceView> = {},
): AdminCuratedResourceView {
  return {
    id: 'cr-1',
    title: 'Serverless Security Guide',
    description: 'Step-by-step IAM checklists.',
    resource_kind: 'guide',
    url: 'https://docs.aws.amazon.com/serverless',
    tags: ['aws', 'security'],
    event: null,
    series: null,
    status: 'published',
    health_status: 'needs_review',
    is_featured: true,
    access_count: 5,
    published_at: '2026-12-01T00:00:00Z',
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
    ...overrides,
  };
}

function makeReport(overrides: Partial<AdminResourceReportView> = {}): AdminResourceReportView {
  return {
    id: 'rep-1',
    source_kind: 'community_resource',
    target_pid: 'cr-1',
    target_title: 'Serverless Security Guide',
    target_url: 'https://docs.aws.amazon.com/serverless',
    target_health_status: 'needs_review',
    reason: 'broken_link',
    details: '404 on subpath',
    status: 'open',
    reporter_id: 'u-1',
    reporter_name: 'Member User',
    resolved_by_id: null,
    resolved_by_name: null,
    resolved_at: null,
    resolution_note: null,
    created_at: '2026-12-02T00:00:00Z',
    updated_at: '2026-12-02T00:00:00Z',
    ...overrides,
  };
}

describe('AdminResourcesPage', () => {
  beforeEach(() => {
    setCsrfToken('csrf-admin-resources');
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  it('creates curated resources, enforces HTTPS URL validation, and resolves open broken-link reports', async () => {
    let items: AdminCuratedResourceView[] = [makeResource()];
    let reports: AdminResourceReportView[] = [makeReport()];
    let createdPayload: Record<string, unknown> | null = null;
    let resolvedPayload: Record<string, unknown> | null = null;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';

      if (url === '/api/v1/me') {
        return jsonResponse({
          id: 'adm-1',
          email: 'admin@example.test',
          name: 'Admin User',
          role: 'admin',
          status: 'active',
          email_verified: true,
          created_at: '2026-01-01T00:00:00Z',
        });
      }
      if (url === '/api/v1/tags') {
        return jsonResponse({ tags: [{ tag: 'aws', count: 2 }] });
      }
      if (url.startsWith('/api/v1/admin/resources/reports/rep-1') && method === 'PATCH') {
        resolvedPayload = JSON.parse(String(init?.body)) as Record<string, unknown>;
        const updated = makeReport({
          status: 'resolved',
          target_health_status: 'healthy',
          target_url: 'https://docs.aws.amazon.com/serverless-v2',
          resolution_note: String(resolvedPayload.resolution_note ?? ''),
        });
        reports = reports.map((r) => (r.id === 'rep-1' ? updated : r));
        return jsonResponse(updated);
      }
      if (url.startsWith('/api/v1/admin/resources/reports') && method === 'GET') {
        return jsonResponse({
          data: reports,
          meta: { page: 1, page_size: 20, total_items: reports.length, total_pages: 1 },
        });
      }
      if (url.startsWith('/api/v1/admin/resources') && method === 'POST') {
        createdPayload = JSON.parse(String(init?.body)) as Record<string, unknown>;
        const created = makeResource({
          id: 'cr-2',
          title: String(createdPayload.title),
          url: String(createdPayload.url),
          health_status: 'healthy',
        });
        items = [created, ...items];
        return jsonResponse(created, 201);
      }
      if (url.startsWith('/api/v1/admin/resources') && method === 'GET') {
        return jsonResponse({
          data: items,
          meta: { page: 1, page_size: 20, total_items: items.length, total_pages: 1 },
        });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/resources']}>
        <AuthProvider>
          <AdminResourcesPage />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Serverless Security Guide')).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();

    // 1. Add resource dialog validates https:// locally before creating
    fireEvent.click(screen.getByRole('button', { name: 'Add resource' }));
    const editorDialog = await screen.findByRole('dialog', { name: 'Add curated resource' });

    fireEvent.change(within(editorDialog).getByLabelText(/Title/i), {
      target: { value: 'Rust AWS Lambda Guide' },
    });
    fireEvent.change(within(editorDialog).getByLabelText(/HTTPS URL/i), {
      target: { value: 'http://insecure.example.test' },
    });
    fireEvent.click(within(editorDialog).getByRole('button', { name: 'Create resource' }));
    expect(await within(editorDialog).findByText(/https:\/\//i)).toBeInTheDocument();

    fireEvent.change(within(editorDialog).getByLabelText(/HTTPS URL/i), {
      target: { value: 'https://www.rust-lang.org' },
    });
    fireEvent.click(within(editorDialog).getByRole('button', { name: 'Create resource' }));

    await waitFor(() => {
      expect(createdPayload).toMatchObject({
        title: 'Rust AWS Lambda Guide',
        url: 'https://www.rust-lang.org',
      });
    });
    expect(await screen.findByText('Added "Rust AWS Lambda Guide" to Resource Library.')).toBeInTheDocument();

    // 2. Switch to Broken-link reports tab & resolve report
    fireEvent.click(screen.getByRole('tab', { name: /Broken-link reports/i }));
    expect(await screen.findByText('404 on subpath')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Resolve' }));
    const triageDialog = await screen.findByRole('dialog', { name: 'Resolve resource report' });
    fireEvent.change(within(triageDialog).getByLabelText(/Updated HTTPS URL/i), {
      target: { value: 'https://docs.aws.amazon.com/serverless-v2' },
    });
    fireEvent.change(within(triageDialog).getByLabelText(/Update resource health/i), {
      target: { value: 'healthy' },
    });
    fireEvent.change(within(triageDialog).getByLabelText(/Resolution note/i), {
      target: { value: 'Updated documentation URL.' },
    });
    fireEvent.click(within(triageDialog).getByRole('button', { name: 'Confirm resolved' }));

    await waitFor(() => {
      expect(resolvedPayload).toMatchObject({
        status: 'resolved',
        health_status: 'healthy',
        updated_url: 'https://docs.aws.amazon.com/serverless-v2',
        resolution_note: 'Updated documentation URL.',
      });
    });
    expect(await screen.findByText(/Report resolved cleanly/i)).toBeInTheDocument();
  });
});

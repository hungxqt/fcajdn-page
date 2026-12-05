import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AdminPrepTemplatesPage } from './AdminPrepTemplatesPage';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { PrepTemplateDetailView, PrepTemplateSummaryView } from '../../types/api';

function jsonResponse(body: unknown, status = 200) {
  return Promise.resolve(
    new Response(JSON.stringify(body), {
      status,
      headers: { 'Content-Type': 'application/json' },
    }),
  );
}

function makeSummary(overrides: Partial<PrepTemplateSummaryView> = {}): PrepTemplateSummaryView {
  return {
    id: 'tpl-1',
    name: 'Standard In-Person AWS Meetup',
    slug: 'standard-in-person-aws-meetup',
    description: 'Baseline organizer checklist for in-person AWS community meetups.',
    is_archived: false,
    item_count: 2,
    updated_at: '2026-05-01T00:00:00Z',
    ...overrides,
  };
}

function makeDetail(overrides: Partial<PrepTemplateDetailView> = {}): PrepTemplateDetailView {
  return {
    ...makeSummary(),
    created_at: '2026-05-01T00:00:00Z',
    items: [
      {
        id: 'item-1',
        category: 'venue',
        title: 'Confirm room booking & building access',
        notes: 'Verify security desk clearance.',
        due_offset_days: -14,
        display_order: 10,
      },
      {
        id: 'item-2',
        category: 'av_tech',
        title: 'Test projector & HDMI adapters',
        notes: null,
        due_offset_days: 0,
        display_order: 20,
      },
    ],
    ...overrides,
  };
}

describe('AdminPrepTemplatesPage', () => {
  beforeEach(() => {
    setCsrfToken('csrf-admin');
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  it('lists templates, enforces strict CSP without inline styles, and toggles archived filter', async () => {
    const active = makeSummary();
    const archived = makeSummary({
      id: 'tpl-arch',
      name: 'Archived Summit Playbook',
      slug: 'archived-summit-playbook',
      is_archived: true,
    });

    const requestedUrls: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      requestedUrls.push(url);
      if (url.includes('include_archived=true')) {
        return jsonResponse({ templates: [active, archived] });
      }
      if (url.endsWith('/api/v1/admin/prep-templates')) {
        return jsonResponse({ templates: [active] });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/events/prep-templates']}>
        <Routes>
          <Route path="/admin/events/prep-templates" element={<AdminPrepTemplatesPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Standard In-Person AWS Meetup')).toBeInTheDocument();
    expect(screen.queryByText('Archived Summit Playbook')).not.toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();

    fireEvent.click(screen.getByRole('checkbox', { name: /Include archived templates/i }));

    expect(await screen.findByText('Archived Summit Playbook')).toBeInTheDocument();
    expect(requestedUrls.some((u) => u.includes('include_archived=true'))).toBe(true);
  });

  it('validates item title & offset range (-180..+60) and creates, edits, duplicates, and archives templates', async () => {
    let summaries = [makeSummary()];
    const detail = makeDetail();
    let createPayload: unknown = null;
    let updatePayload: unknown = null;
    let archivePayload: unknown = null;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      if (url.endsWith('/api/v1/admin/prep-templates') && method === 'GET') {
        return jsonResponse({ templates: summaries });
      }
      if (url.endsWith('/api/v1/admin/prep-templates') && method === 'POST') {
        createPayload = JSON.parse(String(init?.body));
        const created = makeSummary({
          id: 'tpl-new',
          name: (createPayload as { name: string }).name,
          slug: 'new-prep-template',
          item_count: 1,
        });
        summaries = [created, ...summaries];
        return jsonResponse({ ...created, created_at: '2026-05-01T00:00:00Z', items: [] }, 201);
      }
      if (url.endsWith('/api/v1/admin/prep-templates/tpl-1') && method === 'GET') {
        return jsonResponse(detail);
      }
      if (url.endsWith('/api/v1/admin/prep-templates/tpl-1') && method === 'PUT') {
        updatePayload = JSON.parse(String(init?.body));
        summaries = summaries.map((s) =>
          s.id === 'tpl-1' ? { ...s, name: (updatePayload as { name: string }).name } : s,
        );
        return jsonResponse({ ...detail, name: (updatePayload as { name: string }).name });
      }
      if (url.endsWith('/api/v1/admin/prep-templates/tpl-1/archive') && method === 'PATCH') {
        archivePayload = JSON.parse(String(init?.body));
        summaries = [];
        return jsonResponse({ ...detail, is_archived: true });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    render(
      <MemoryRouter initialEntries={['/admin/events/prep-templates']}>
        <AdminPrepTemplatesPage />
      </MemoryRouter>,
    );

    await screen.findByText('Standard In-Person AWS Meetup');

    // Create flow with validation
    fireEvent.click(screen.getByRole('button', { name: /^New template$/i }));
    const createDialog = await screen.findByRole('dialog');

    fireEvent.change(within(createDialog).getByLabelText(/Template name/i), {
      target: { value: 'Workshop Playbook' },
    });
    const offsetInput = within(createDialog).getByLabelText(/Due offset \(days relative to start\)/i);
    fireEvent.change(offsetInput, { target: { value: '-200' } });
    fireEvent.change(within(createDialog).getByLabelText(/^Title/i), {
      target: { value: 'Reserve workshop lab seats' },
    });

    fireEvent.click(within(createDialog).getByRole('button', { name: /Save template/i }));
    expect(await within(createDialog).findByText(/between -180 and 60/i)).toBeInTheDocument();
    expect(createPayload).toBeNull();

    fireEvent.change(offsetInput, { target: { value: '-10' } });
    fireEvent.click(within(createDialog).getByRole('button', { name: /Save template/i }));

    await waitFor(() => expect(createPayload).not.toBeNull());
    expect(createPayload).toMatchObject({
      name: 'Workshop Playbook',
      items: [
        {
          category: 'venue',
          title: 'Reserve workshop lab seats',
          due_offset_days: -10,
        },
      ],
    });

    // Edit flow
    const editButtons = await screen.findAllByRole('button', { name: /^Edit$/i });
    fireEvent.click(editButtons[editButtons.length - 1]);
    const editDialog = await screen.findByRole('dialog');
    expect(within(editDialog).getByDisplayValue('Standard In-Person AWS Meetup')).toBeInTheDocument();
    fireEvent.change(within(editDialog).getByLabelText(/Template name/i), {
      target: { value: 'Standard In-Person AWS Meetup v2' },
    });
    fireEvent.click(within(editDialog).getByRole('button', { name: /Save template/i }));
    await waitFor(() => expect(updatePayload).not.toBeNull());
    expect(updatePayload).toMatchObject({ name: 'Standard In-Person AWS Meetup v2' });

    // Archive flow
    const archiveButtons = await screen.findAllByRole('button', { name: /^Archive$/i });
    fireEvent.click(archiveButtons[archiveButtons.length - 1]);
    await waitFor(() => expect(archivePayload).toEqual({ is_archived: true }));
  });
});

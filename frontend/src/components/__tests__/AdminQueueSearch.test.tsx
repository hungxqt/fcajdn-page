import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { AdminRegistrationsQueuePage } from '../../pages/admin/AdminRegistrationsQueuePage';
import { AdminReviewQueuePage } from '../../pages/admin/AdminReviewQueuePage';
import { AdminWaitlistPage } from '../../pages/admin/AdminWaitlistPage';

function LocationProbe() {
  const loc = useLocation();
  return <div data-testid="location-search">{loc.search}</div>;
}

function emptyListResponse() {
  return new Response(
    JSON.stringify({
      data: [],
      meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
    }),
    { status: 200, headers: { 'Content-Type': 'application/json' } },
  );
}

describe('Finding 6 Admin queue ?q= debounced search & URL sync', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
  });

  it('AdminRegistrationsQueuePage hydrates ?q=, ignores 1-char terms, and debounces >=2-char queries', async () => {
    const requestedUrls: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      requestedUrls.push(url);
      return emptyListResponse();
    });

    render(
      <MemoryRouter initialEntries={['/admin/registrations?status=pending&q=nguyen&page=2']}>
        <Routes>
          <Route
            path="/admin/registrations"
            element={
              <>
                <AdminRegistrationsQueuePage />
                <LocationProbe />
              </>
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    const searchInput = screen.getByLabelText('Tìm theo tên, email ứng viên hoặc sự kiện');
    expect(searchInput).toHaveValue('nguyen');

    await waitFor(() => {
      expect(requestedUrls.some((u) => u.includes('/api/v1/admin/registrations') && u.includes('q=nguyen'))).toBe(
        true,
      );
    });

    const countBeforeSingleChar = requestedUrls.length;
    fireEvent.change(searchInput, { target: { value: 'a' } });
    await act(async () => {
      await new Promise((r) => setTimeout(r, 360));
    });
    expect(requestedUrls.length).toBe(countBeforeSingleChar);
    expect(screen.getByTestId('location-search').textContent).toContain('q=nguyen');

    fireEvent.change(searchInput, { target: { value: '  lan anh  ' } });
    await waitFor(
      () => {
        const lastRegReq = [...requestedUrls]
          .reverse()
          .find((u) => u.includes('/api/v1/admin/registrations'));
        expect(lastRegReq).toBeDefined();
        const parsed = new URL(lastRegReq!, 'http://localhost');
        expect(parsed.searchParams.get('q')).toBe('lan anh');
        expect(parsed.searchParams.get('page')).toBe('1');
      },
      { timeout: 1500 },
    );

    fireEvent.change(searchInput, { target: { value: '' } });
    await waitFor(
      () => {
        expect(screen.getByTestId('location-search').textContent).not.toContain('q=');
      },
      { timeout: 1500 },
    );
  });

  it('AdminReviewQueuePage hydrates ?q=, ignores 1-char terms, and debounces >=2-char queries', async () => {
    const requestedUrls: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      requestedUrls.push(url);
      return emptyListResponse();
    });

    render(
      <MemoryRouter initialEntries={['/admin/submissions?status=pending&q=rust']}>
        <Routes>
          <Route
            path="/admin/submissions"
            element={
              <>
                <AdminReviewQueuePage />
                <LocationProbe />
              </>
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    const searchInput = screen.getByLabelText('Tìm theo chủ đề, thẻ, diễn giả hoặc sự kiện');
    expect(searchInput).toHaveValue('rust');

    await waitFor(() => {
      expect(
        requestedUrls.some((u) => u.includes('/api/v1/admin/speaker-submissions') && u.includes('q=rust')),
      ).toBe(true);
    });

    const countBeforeSingleChar = requestedUrls.length;
    fireEvent.change(searchInput, { target: { value: 'x' } });
    await act(async () => {
      await new Promise((r) => setTimeout(r, 360));
    });
    expect(requestedUrls.length).toBe(countBeforeSingleChar);

    fireEvent.change(searchInput, { target: { value: 'loco' } });
    await waitFor(
      () => {
        const lastReviewReq = [...requestedUrls]
          .reverse()
          .find((u) => u.includes('/api/v1/admin/speaker-submissions'));
        expect(lastReviewReq).toBeDefined();
        const parsed = new URL(lastReviewReq!, 'http://localhost');
        expect(parsed.searchParams.get('q')).toBe('loco');
        expect(parsed.searchParams.get('page')).toBe('1');
      },
      { timeout: 1500 },
    );
  });

  it('AdminWaitlistPage passes ?q= to /api/v1/admin/waitlist and clears cleanly', async () => {
    const requestedUrls: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      requestedUrls.push(url);
      return emptyListResponse();
    });

    render(
      <MemoryRouter initialEntries={['/admin/waitlist?q=hanh']}>
        <Routes>
          <Route
            path="/admin/waitlist"
            element={
              <>
                <AdminWaitlistPage />
                <LocationProbe />
              </>
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    const searchInput = screen.getByLabelText('Tìm theo tên, email hoặc sự kiện');
    expect(searchInput).toHaveValue('hanh');

    await waitFor(() => {
      expect(
        requestedUrls.some((u) => u.includes('/api/v1/admin/waitlist') && u.includes('q=hanh')),
      ).toBe(true);
    });

    fireEvent.change(searchInput, { target: { value: '' } });
    await waitFor(
      () => {
        expect(screen.getByTestId('location-search').textContent).not.toContain('q=');
      },
      { timeout: 1500 },
    );
  });
});

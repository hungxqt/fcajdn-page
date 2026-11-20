import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { EventBannerManager } from '../admin/EventBannerManager';
import { EventBannerImage } from '../events/EventBannerImage';
import { clearSession, saveSession } from '../../lib/storage';
import type { AdminEventView, EventBannerView, EventView } from '../../types/api';

function makeBanner(overrides: Partial<EventBannerView> = {}): EventBannerView {
  return {
    id: 'ban-1',
    url: '/api/v1/events/ev-1/banner/ban-1',
    content_type: 'image/webp',
    width: 1280,
    height: 720,
    size_bytes: 120_000,
    updated_at: '2026-11-17T08:00:00Z',
    ...overrides,
  };
}

function makeEvent(overrides: Partial<EventView> = {}): EventView {
  return {
    id: 'ev-1',
    title: 'Rust Summit Hanoi',
    description: 'Chi tiết sự kiện',
    status: 'published',
    starts_at: '2026-12-20T02:00:00Z',
    ends_at: '2026-12-20T09:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'in_person',
      venue_name: 'Hall A',
      venue_address: 'Hanoi',
      online_url: null,
    },
    capacity: 100,
    registered_count: 10,
    seats_remaining: 90,
    registration_closes_at: null,
    registration_window: { is_open: true, closes_at: null, waitlist_available: false },
    cancellation_deadline: null,
    speaker_application_window: {
      enabled: true,
      closes_at: null,
      is_open: true,
    },
    speaker_materials_closes_at: null,
    max_speakers: 5,
    approved_speaker_count: 0,
    banner_version: '2',
    banner: makeBanner(),
    published_at: '2026-11-10T00:00:00Z',
    cancelled_at: null,
    cancellation_reason: null,
    created_at: '2026-11-01T00:00:00Z',
    updated_at: '2026-11-17T08:00:00Z',
    viewer: { participation: null, can_manage: true, can_join_waitlist: false },
    ...overrides,
  };
}

describe('Finding 7 EventBannerImage & EventBannerManager', () => {
  const originalCreateImageBitmap = globalThis.createImageBitmap;
  const originalCreateObjectURL = URL.createObjectURL;
  const originalRevokeObjectURL = URL.revokeObjectURL;

  beforeEach(() => {
    clearSession();
    saveSession('admin-jwt', 3600);
    URL.createObjectURL = vi.fn(() => 'blob:mock-banner-url');
    URL.revokeObjectURL = vi.fn();
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    globalThis.createImageBitmap = originalCreateImageBitmap;
    URL.createObjectURL = originalCreateObjectURL;
    URL.revokeObjectURL = originalRevokeObjectURL;
    clearSession();
  });

  it('rejects unsupported file types, > 5 MiB files, and images smaller than 320x180', async () => {
    const onUpdated = vi.fn();
    render(<EventBannerManager event={makeEvent({ banner: null, banner_version: '0' })} onEventUpdated={onUpdated} />);

    const input = screen.getByLabelText('Chọn tệp ảnh bìa') as HTMLInputElement;

    const svgFile = new File(['<svg></svg>'], 'bad.svg', { type: 'image/svg+xml' });
    fireEvent.change(input, { target: { files: [svgFile] } });
    expect(await screen.findByText(/Chỉ chấp nhận tệp ảnh JPEG, PNG hoặc WebP/)).toBeInTheDocument();

    const oversized = new File([new Uint8Array(5 * 1024 * 1024 + 1)], 'huge.png', {
      type: 'image/png',
    });
    fireEvent.change(input, { target: { files: [oversized] } });
    expect(await screen.findByText(/vượt quá dung lượng tối đa 5 MiB/)).toBeInTheDocument();

    const closeSpy = vi.fn();
    globalThis.createImageBitmap = vi.fn(async () => ({
      width: 240,
      height: 120,
      close: closeSpy,
    })) as unknown as typeof createImageBitmap;

    const tiny = new File([new Uint8Array(1024)], 'tiny.webp', { type: 'image/webp' });
    fireEvent.change(input, { target: { files: [tiny] } });
    expect(await screen.findByText(/tối thiểu là 320×180 pixel/)).toBeInTheDocument();
    expect(closeSpy).toHaveBeenCalled();
    expect(screen.queryByRole('button', { name: 'Tải ảnh bìa lên' })).toBeNull();
  });

  it('uploads valid banner with If-Match and Upload-Attempt-ID, reusing Attempt-ID across retries', async () => {
    globalThis.createImageBitmap = vi.fn(async () => ({
      width: 1600,
      height: 900,
      close: vi.fn(),
    })) as unknown as typeof createImageBitmap;

    const recordedCalls: { url: string; method: string; ifMatch: string | null; attemptId: string | null }[] = [];
    let attemptNum = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const headers = new Headers(init?.headers);
      recordedCalls.push({
        url,
        method: init?.method ?? 'GET',
        ifMatch: headers.get('If-Match'),
        attemptId: headers.get('Upload-Attempt-ID'),
      });
      attemptNum += 1;
      if (attemptNum === 1) {
        return new Response(
          JSON.stringify({ error: 'service_unavailable', description: 'Busy' }),
          { status: 503 },
        );
      }
      const nextEvent: AdminEventView = {
        ...makeEvent({ banner_version: '3', banner: makeBanner({ id: 'ban-new', width: 1600, height: 900 }) }),
        venue_capacity_limit: null,
        general_registered_count: 10,
        extra_registered_count: 0,
        total_registered_count: 10,
        allocated_extra_count: 0,
        active_allocated_extra_count: 0,
        effective_capacity: 100,
        eligible_general_pending_count: 0,
        stalled_pending_count: 0,
        stale_pending_count: 0,
        pending_application_count: 0,
        waitlisted_count: 0,
      };
      return new Response(JSON.stringify(nextEvent), { status: 200 });
    });

    const onUpdated = vi.fn();
    render(
      <EventBannerManager
        event={makeEvent({ banner: null, banner_version: '2' })}
        onEventUpdated={onUpdated}
      />,
    );

    const input = screen.getByLabelText('Chọn tệp ảnh bìa') as HTMLInputElement;
    const validFile = new File([new Uint8Array(4096)], 'banner.jpg', { type: 'image/jpeg' });
    fireEvent.change(input, { target: { files: [validFile] } });

    const uploadBtn = await screen.findByRole('button', { name: 'Tải ảnh bìa lên' });
    fireEvent.click(uploadBtn);

    expect(await screen.findByText(/Hệ thống tạm thời bận/)).toBeInTheDocument();

    // Retry the same upload; Upload-Attempt-ID must match the failed attempt
    fireEvent.click(screen.getByRole('button', { name: 'Tải ảnh bìa lên' }));

    await waitFor(() => {
      expect(onUpdated).toHaveBeenCalledTimes(1);
    });

    expect(recordedCalls).toHaveLength(2);
    expect(recordedCalls[0]).toMatchObject({
      url: '/api/v1/admin/events/ev-1/banner',
      method: 'PUT',
      ifMatch: '"banner-2"',
    });
    expect(recordedCalls[0]?.attemptId).toBeTruthy();
    expect(recordedCalls[1]?.attemptId).toBe(recordedCalls[0]?.attemptId);
    expect(await screen.findByText(/Đã cập nhật ảnh bìa sự kiện thành công/)).toBeInTheDocument();
  });

  it('handles 412 version conflict with refresh action and deletes banner with If-Match', async () => {
    const refreshedEvent: AdminEventView = {
      ...makeEvent({ banner_version: '5', banner: makeBanner({ id: 'ban-5' }) }),
      venue_capacity_limit: null,
      general_registered_count: 10,
      extra_registered_count: 0,
      total_registered_count: 10,
      allocated_extra_count: 0,
      active_allocated_extra_count: 0,
      effective_capacity: 100,
      eligible_general_pending_count: 0,
      stalled_pending_count: 0,
      stale_pending_count: 0,
      pending_application_count: 0,
      waitlisted_count: 0,
    };
    const deletedEvent: AdminEventView = {
      ...makeEvent({ banner_version: '6', banner: null }),
      venue_capacity_limit: null,
      general_registered_count: 10,
      extra_registered_count: 0,
      total_registered_count: 10,
      allocated_extra_count: 0,
      active_allocated_extra_count: 0,
      effective_capacity: 100,
      eligible_general_pending_count: 0,
      stalled_pending_count: 0,
      stale_pending_count: 0,
      pending_application_count: 0,
      waitlisted_count: 0,
    };

    const requests: { url: string; method: string; ifMatch: string | null }[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      const headers = new Headers(init?.headers);
      requests.push({ url, method, ifMatch: headers.get('If-Match') });

      if (method === 'DELETE' && headers.get('If-Match') === '"banner-2"') {
        return new Response(
          JSON.stringify({ error: 'banner_version_conflict', description: 'Stale' }),
          { status: 412 },
        );
      }
      if (method === 'GET' && url === '/api/v1/events/ev-1') {
        return new Response(JSON.stringify(refreshedEvent), { status: 200 });
      }
      if (method === 'DELETE' && headers.get('If-Match') === '"banner-5"') {
        return new Response(JSON.stringify(deletedEvent), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    const onUpdated = vi.fn();
    const { rerender } = render(<EventBannerManager event={makeEvent()} onEventUpdated={onUpdated} />);

    fireEvent.click(screen.getByRole('button', { name: 'Xóa ảnh bìa' }));
    expect(await screen.findByText(/Ảnh bìa sự kiện vừa được cập nhật ở nơi khác/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Làm mới phiên bản' }));
    await waitFor(() => {
      expect(onUpdated).toHaveBeenCalledWith(refreshedEvent);
    });

    rerender(<EventBannerManager event={refreshedEvent} onEventUpdated={onUpdated} />);
    fireEvent.click(screen.getByRole('button', { name: 'Xóa ảnh bìa' }));

    await waitFor(() => {
      expect(onUpdated).toHaveBeenCalledWith(deletedEvent);
    });
    expect(requests.some((r) => r.method === 'DELETE' && r.ifMatch === '"banner-5"')).toBe(true);
  });

  it('EventBannerImage fetches draft banners with Authorization header and sets fetchPriority on hero', async () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(new Uint8Array([105, 109, 103]), {
        status: 200,
        headers: { 'Content-Type': 'image/webp' },
      }),
    );

    const banner = makeBanner({ url: '/api/v1/events/ev-draft/banner/b-1', width: 1200, height: 675 });
    const { unmount } = render(
      <EventBannerImage
        banner={banner}
        eventTitle="Draft Conf"
        eventStatus="draft"
        priority="high"
      />,
    );

    const draftImg = await screen.findByRole('img', { name: 'Ảnh bìa sự kiện Draft Conf' });
    expect(draftImg).toHaveAttribute('src', 'blob:mock-banner-url');
    expect(draftImg).toHaveAttribute('width', '1200');
    expect(draftImg).toHaveAttribute('height', '675');
    expect(draftImg).toHaveAttribute('fetchpriority', 'high');
    expect(draftImg).not.toHaveAttribute('loading', 'lazy');
    expect(fetchSpy).toHaveBeenCalledWith(
      '/api/v1/events/ev-draft/banner/b-1',
      expect.objectContaining({
        method: 'GET',
        headers: expect.objectContaining({ Authorization: 'Bearer admin-jwt' }),
      }),
    );

    unmount();
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:mock-banner-url');

    // Public published card banner renders URL directly with lazy loading
    fetchSpy.mockClear();
    render(
      <EventBannerImage
        banner={makeBanner()}
        eventTitle="Public Conf"
        eventStatus="published"
      />,
    );
    const pubImg = screen.getByRole('img', { name: 'Ảnh bìa sự kiện Public Conf' });
    expect(pubImg).toHaveAttribute('src', '/api/v1/events/ev-1/banner/ban-1');
    expect(pubImg).toHaveAttribute('loading', 'lazy');
    expect(fetchSpy).not.toHaveBeenCalled();
  });
});

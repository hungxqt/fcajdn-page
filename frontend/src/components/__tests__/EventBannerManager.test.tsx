import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { EventBannerManager } from '../admin/EventBannerManager';
import { EventBannerImage } from '../events/EventBannerImage';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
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
    selection_criteria_note: null,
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
    registration_opens_at: null,
    registration_closes_at: null,
    registration_window: {
      opens_at: null,
      closes_at: null,
      is_open: true,
    },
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
    has_recap: false,
    has_recording: false,
    recap_markdown: null,
    recording_url: null,
    intake_questions: [],
    series: null,
    topic_tags: [],
    qa_enabled: true,
    qa_require_check_in: false,
    networking_directory_enabled: true,
    live_engagement_enabled: true,
    created_at: '2026-11-01T00:00:00Z',
    updated_at: '2026-11-17T08:00:00Z',
    viewer: {
      participation: null,
      attendee_participation: null,
      speaker_participation: null,
      co_speaker_participation: null,
      self_service_restricted: false,
      restriction: null,
      can_manage: true,
      staff_role: null,
    },
    ...overrides,
  };
}

describe('Finding 7 EventBannerImage & EventBannerManager', () => {
  const originalCreateImageBitmap = globalThis.createImageBitmap;
  const originalCreateObjectURL = URL.createObjectURL;
  const originalRevokeObjectURL = URL.revokeObjectURL;

  beforeEach(() => {
    clearCsrfToken();
    setCsrfToken('admin-csrf');
    URL.createObjectURL = vi.fn(() => 'blob:mock-banner-url');
    URL.revokeObjectURL = vi.fn();
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    globalThis.createImageBitmap = originalCreateImageBitmap;
    URL.createObjectURL = originalCreateObjectURL;
    URL.revokeObjectURL = originalRevokeObjectURL;
    clearCsrfToken();
  });

  it('opens the visually hidden, labelled input on click, Enter, and Space', async () => {
    const user = userEvent.setup();
    render(
      <>
        <EventBannerManager
          event={makeEvent({ banner: null, banner_version: '0' })}
          onEventUpdated={vi.fn()}
        />
        <button type="button">Next control</button>
      </>,
    );

    const chooser = screen.getByRole('button', { name: 'Click or drop an image to upload' });
    const input = screen.getByLabelText('Choose cover image file');
    const openPicker = vi.spyOn(input, 'click');
    expect(input.closest('.sr-only')).toBeInTheDocument();
    expect(input).toHaveAttribute('tabindex', '-1');
    expect(chooser).toHaveAccessibleDescription(/JPEG, PNG, or WebP.*Up to 5 MiB.*320×180/);
    expect(chooser).toHaveClass('h-auto!', 'border-dashed');
    expect(chooser).toHaveAttribute('data-slot', 'button');
    expect(screen.queryByRole('img')).not.toBeInTheDocument();

    await user.tab();
    expect(chooser).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(openPicker).toHaveBeenCalledTimes(1);
    await user.keyboard('[Space]');
    expect(openPicker).toHaveBeenCalledTimes(2);
    await user.click(chooser);
    expect(openPicker).toHaveBeenCalledTimes(3);
    await user.tab();
    expect(screen.getByRole('button', { name: 'Next control' })).toHaveFocus();
  });

  it('validates dropped files and previews one valid image before upload', async () => {
    const onUpdated = vi.fn();
    render(
      <EventBannerManager
        event={makeEvent({ banner: null, banner_version: '0' })}
        onEventUpdated={onUpdated}
      />,
    );
    const chooser = screen.getByRole('button', { name: 'Click or drop an image to upload' });
    const valid = new File(['image bytes'], 'cover.webp', { type: 'image/webp' });
    const invalid = new File(['text bytes'], 'cover.txt', { type: 'text/plain' });

    expect(fireEvent.dragOver(chooser, { dataTransfer: { types: ['Files'] } })).toBe(false);
    expect(chooser).toHaveAttribute('data-dragging', 'true');
    fireEvent.dragLeave(chooser);
    expect(chooser).not.toHaveAttribute('data-dragging');

    fireEvent.drop(chooser, { dataTransfer: { files: [valid, valid] } });
    expect(await screen.findByText('Choose one cover image at a time.')).toBeInTheDocument();
    fireEvent.drop(chooser, { dataTransfer: { files: [invalid] } });
    expect(await screen.findByText(/Only JPEG, PNG, or WebP image files are accepted/)).toBeInTheDocument();
    expect(screen.getByLabelText('Choose cover image file')).toHaveAttribute('aria-invalid', 'true');
    expect(screen.queryByRole('button', { name: 'Upload cover image' })).not.toBeInTheDocument();

    expect(fireEvent.drop(chooser, { dataTransfer: { files: [valid] } })).toBe(false);
    const preview = await screen.findByRole('img', { name: 'Preview of the new cover image for Rust Summit Hanoi' });
    expect(preview.parentElement).toHaveClass('event-banner-frame');
    expect(URL.createObjectURL).toHaveBeenCalledWith(valid);
    expect(screen.getByRole('button', { name: 'Upload cover image' })).toBeEnabled();
    expect(screen.getByRole('button', { name: 'Choose another image' })).toBe(chooser);
    expect(onUpdated).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: 'Clear selection' }));
    expect(screen.queryByRole('img')).not.toBeInTheDocument();
    expect(chooser).toHaveAccessibleName('Click or drop an image to upload');
  });

  it('shows the saved 16:9 cover with Replace and Remove actions', async () => {
    const user = userEvent.setup();
    render(<EventBannerManager event={makeEvent()} onEventUpdated={vi.fn()} />);

    const preview = screen.getByRole('img', { name: 'Cover image for Rust Summit Hanoi' });
    expect(preview.parentElement).toHaveClass('aspect-video');
    expect(screen.queryByRole('button', { name: 'Click or drop an image to upload' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Remove cover image' })).toBeEnabled();
    const openPicker = vi.spyOn(screen.getByLabelText('Choose cover image file'), 'click');
    await user.click(screen.getByRole('button', { name: 'Replace cover image' }));
    expect(openPicker).toHaveBeenCalledTimes(1);
  });

  it('rejects unsupported file types, > 5 MiB files, and images smaller than 320x180', async () => {
    const onUpdated = vi.fn();
    render(<EventBannerManager event={makeEvent({ banner: null, banner_version: '0' })} onEventUpdated={onUpdated} />);

    const input = screen.getByLabelText('Choose cover image file') as HTMLInputElement;

    const svgFile = new File(['<svg></svg>'], 'bad.svg', { type: 'image/svg+xml' });
    fireEvent.change(input, { target: { files: [svgFile] } });
    expect(await screen.findByText(/Only JPEG, PNG, or WebP image files are accepted/)).toBeInTheDocument();

    const oversized = new File([new Uint8Array(5 * 1024 * 1024 + 1)], 'huge.png', {
      type: 'image/png',
    });
    fireEvent.change(input, { target: { files: [oversized] } });
    expect(await screen.findByText(/exceeds the 5 MiB maximum size/)).toBeInTheDocument();

    const closeSpy = vi.fn();
    globalThis.createImageBitmap = vi.fn(async () => ({
      width: 240,
      height: 120,
      close: closeSpy,
    })) as unknown as typeof createImageBitmap;

    const tiny = new File([new Uint8Array(1024)], 'tiny.webp', { type: 'image/webp' });
    fireEvent.change(input, { target: { files: [tiny] } });
    expect(await screen.findByText(/at least 320×180 pixels/)).toBeInTheDocument();
    expect(closeSpy).toHaveBeenCalled();
    expect(screen.queryByRole('button', { name: 'Upload cover image' })).toBeNull();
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
        venue_capacity_limit: 100,
        pending_application_count: 0,
        stale_pending_count: 0,
        finalized_at: null,
        rsvp_reconfirmation_enabled: true,
        rsvp_reconfirmation_lead_hours: 48,
        rsvp_reconfirmation_auto_release_enabled: false,
        rsvp_reconfirmation_deadline_hours: null,
        rsvp_reconfirmation_sent_at: null,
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

    const input = screen.getByLabelText('Choose cover image file') as HTMLInputElement;
    const validFile = new File([new Uint8Array(4096)], 'banner.jpg', { type: 'image/jpeg' });
    fireEvent.change(input, { target: { files: [validFile] } });

    const uploadBtn = await screen.findByRole('button', { name: 'Upload cover image' });
    fireEvent.click(uploadBtn);
    expect(uploadBtn).toHaveAttribute('aria-busy', 'true');
    expect(screen.getByLabelText('Choose cover image file')).toBeDisabled();

    expect(await screen.findByText(/The service is temporarily unavailable/)).toBeInTheDocument();

    // Retry the same upload; Upload-Attempt-ID must match the failed attempt
    fireEvent.click(screen.getByRole('button', { name: 'Upload cover image' }));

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
    expect(await screen.findByText(/Event cover image updated/)).toBeInTheDocument();
  });

  it('handles 412 version conflict with refresh action and deletes banner with If-Match', async () => {
    const refreshedEvent: AdminEventView = {
      ...makeEvent({ banner_version: '5', banner: makeBanner({ id: 'ban-5' }) }),
      venue_capacity_limit: 100,
      pending_application_count: 0,
      stale_pending_count: 0,
      finalized_at: null,
      rsvp_reconfirmation_enabled: true,
      rsvp_reconfirmation_lead_hours: 48,
      rsvp_reconfirmation_auto_release_enabled: false,
      rsvp_reconfirmation_deadline_hours: null,
      rsvp_reconfirmation_sent_at: null,
    };
    const deletedEvent: AdminEventView = {
      ...makeEvent({ banner_version: '6', banner: null }),
      venue_capacity_limit: 100,
      pending_application_count: 0,
      stale_pending_count: 0,
      finalized_at: null,
      rsvp_reconfirmation_enabled: true,
      rsvp_reconfirmation_lead_hours: 48,
      rsvp_reconfirmation_auto_release_enabled: false,
      rsvp_reconfirmation_deadline_hours: null,
      rsvp_reconfirmation_sent_at: null,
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

    fireEvent.click(screen.getByRole('button', { name: 'Remove cover image' }));
    expect(await screen.findByText(/The event cover was updated elsewhere/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Refresh version' }));
    await waitFor(() => {
      expect(onUpdated).toHaveBeenCalledWith(refreshedEvent);
    });

    rerender(<EventBannerManager event={refreshedEvent} onEventUpdated={onUpdated} />);
    fireEvent.click(screen.getByRole('button', { name: 'Remove cover image' }));

    await waitFor(() => {
      expect(onUpdated).toHaveBeenCalledWith(deletedEvent);
    });
    expect(requests.some((r) => r.method === 'DELETE' && r.ifMatch === '"banner-5"')).toBe(true);
    rerender(<EventBannerManager event={deletedEvent} onEventUpdated={onUpdated} />);
    expect(screen.getByRole('button', { name: 'Click or drop an image to upload' })).toBeEnabled();
    expect(screen.queryByRole('img')).not.toBeInTheDocument();
  });

  it('EventBannerImage fetches draft banners with credentials: "include" and sets fetchPriority on hero', async () => {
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

    const draftImg = await screen.findByRole('img', { name: 'Cover image for Draft Conf' });
    expect(draftImg).toHaveAttribute('src', 'blob:mock-banner-url');
    expect(draftImg).toHaveAttribute('width', '1200');
    expect(draftImg).toHaveAttribute('height', '675');
    expect(draftImg).toHaveAttribute('fetchpriority', 'high');
    expect(draftImg).not.toHaveAttribute('loading', 'lazy');
    expect(fetchSpy).toHaveBeenCalledWith(
      '/api/v1/events/ev-draft/banner/b-1',
      expect.objectContaining({
        method: 'GET',
        credentials: 'include',
      }),
    );
    const callHeaders = new Headers(fetchSpy.mock.calls[0]?.[1]?.headers);
    expect(callHeaders.get('Authorization')).toBeNull();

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
    const pubImg = screen.getByRole('img', { name: 'Cover image for Public Conf' });
    expect(pubImg).toHaveAttribute('src', '/api/v1/events/ev-1/banner/ban-1');
    expect(pubImg).toHaveAttribute('loading', 'lazy');
    expect(fetchSpy).not.toHaveBeenCalled();
  });
});

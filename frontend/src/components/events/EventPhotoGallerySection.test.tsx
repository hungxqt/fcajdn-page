import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { EventPhotoGallerySection } from './EventPhotoGallerySection';
import type { EventPhotoGalleryView, EventPhotoItemView, UserView } from '../../types/api';

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function makeUser(): UserView {
  return {
    id: 'user-1',
    email: 'attendee@example.test',
    name: 'Lan Attendee',
    role: 'user',
    status: 'active',
    email_verified: true,
    email_ownership: { status: 'proven', verified_at: '2026-10-01T00:00:00Z' },
    verification: { status: 'verified', method: 'email_link', verified_at: '2026-10-01T00:00:00Z' },
    created_at: '2026-09-01T00:00:00Z',
    pending_email_change: null,
    avatar_version: '0',
    avatar: null,
    has_password: true,
    mfa_enabled: false,
    mfa_enabled_at: null,
    headline: null,
    default_speaker_bio: null,
    github_url: null,
    linkedin_url: null,
    website_url: null,
    profile: null,
  } as unknown as UserView;
}

const samplePhotos: EventPhotoItemView[] = [
  {
    id: 'photo-1',
    caption: 'Opening keynote with AWS architects',
    alt_text: 'Speaker presenting opening keynote slides on stage',
    display_order: 0,
    is_featured: true,
    is_cover: true,
    thumb_url: '/api/v1/events/ev-1/photos/photo-1/thumb',
    full_url: '/api/v1/events/ev-1/photos/photo-1/full',
    download_url: '/api/v1/events/ev-1/photos/photo-1/full?download=1',
    thumb_width: 640,
    thumb_height: 480,
    full_width: 1600,
    full_height: 1200,
    created_at: '2026-11-01T10:00:00Z',
  },
  {
    id: 'photo-2',
    caption: 'Live Q&A with attendees',
    alt_text: 'Audience member asking a question during Q&A',
    display_order: 1,
    is_featured: false,
    is_cover: false,
    thumb_url: '/api/v1/events/ev-1/photos/photo-2/thumb',
    full_url: '/api/v1/events/ev-1/photos/photo-2/full',
    download_url: '/api/v1/events/ev-1/photos/photo-2/full?download=1',
    thumb_width: 640,
    thumb_height: 480,
    full_width: 1600,
    full_height: 1200,
    created_at: '2026-11-01T10:05:00Z',
  },
];

function makeGallery(items: EventPhotoItemView[], total = items.length): EventPhotoGalleryView {
  return {
    event_id: 'ev-1',
    album: {
      visibility: 'public',
      cover_photo_id: 'photo-1',
      album_note: 'Highlights from the Da Nang community summit.',
      photographer_credit: 'FCAJ Media Team',
      published_at: '2026-11-02T00:00:00Z',
    },
    can_request_takedown: true,
    items,
    page: 1,
    page_size: 24,
    total,
  };
}

describe('EventPhotoGallerySection', () => {
  beforeEach(() => {
    setCsrfToken('csrf-test-photos');
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  it('hides cleanly when album returns 404 without inline styles', async () => {
    const onAvail = vi.fn();
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.startsWith('/api/v1/me')) {
        return jsonResponse({}, 401);
      }
      return jsonResponse({ error: 'not_found', description: 'Hidden' }, 404);
    });

    const { container } = render(
      <AuthProvider>
        <EventPhotoGallerySection
          eventId="ev-1"
          eventTitle="Community Summit"
          onAvailabilityChange={onAvail}
        />
      </AuthProvider>,
    );

    await waitFor(() => {
      expect(onAvail).toHaveBeenCalledWith(false);
    });
    expect(container.querySelector('#photos')).toBeNull();
    expect(container.querySelectorAll('[style]').length).toBe(0);
  });

  it('renders responsive grid, supports featured filter, keyboard lightbox, download URL, and takedown flow', async () => {
    const requestedUrls: string[] = [];
    let submitCount = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      requestedUrls.push(url);
      if (url.startsWith('/api/v1/me')) {
        return jsonResponse(makeUser());
      }
      if (url.includes('featured_only=true')) {
        return jsonResponse(makeGallery([samplePhotos[0]], 1));
      }
      if (url.startsWith('/api/v1/events/ev-1/photos/photo-2/takedown-requests') && init?.method === 'POST') {
        submitCount += 1;
        return jsonResponse(
          {
            id: 'td-1',
            event_id: 'ev-1',
            photo_id: 'photo-2',
            reason: 'I would prefer not to appear in the public gallery.',
            status: 'pending',
            created_at: '2026-11-02T09:00:00Z',
          },
          201,
        );
      }
      if (url.startsWith('/api/v1/events/ev-1/photos')) {
        return jsonResponse(makeGallery(samplePhotos, 2));
      }
      return jsonResponse({}, 404);
    });

    const writeTextMock = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: writeTextMock },
    });

    const onAvail = vi.fn();
    const { container } = render(
      <AuthProvider>
        <EventPhotoGallerySection
          eventId="ev-1"
          eventTitle="Community Summit"
          onAvailabilityChange={onAvail}
        />
      </AuthProvider>,
    );

    await screen.findByRole('heading', { name: 'Event photos' });
    await waitFor(() => {
      expect(onAvail).toHaveBeenCalledWith(true);
    });
    expect(screen.getByText('Highlights from the Da Nang community summit.')).toBeInTheDocument();
    expect(screen.getByText('Photography by FCAJ Media Team')).toBeInTheDocument();

    // Verify Share album copies #photos link
    fireEvent.click(screen.getByRole('button', { name: /Share album/i }));
    await waitFor(() => {
      expect(writeTextMock).toHaveBeenCalledWith(expect.stringContaining('#photos'));
    });

    // Open lightbox on photo 1, navigate with ArrowRight -> photo 2
    const firstTile = screen.getByRole('button', {
      name: /Open photo 1: Opening keynote with AWS architects/i,
    });
    fireEvent.click(firstTile);

    const dialogs = await screen.findAllByRole('dialog');
    const lightbox = dialogs[0];
    expect(within(lightbox).getByText('Photo 1 of 2')).toBeInTheDocument();
    const downloadLink = within(lightbox).getByRole('link', { name: /Download/i });
    expect(downloadLink).toHaveAttribute('href', '/api/v1/events/ev-1/photos/photo-1/full?download=1');

    fireEvent.keyDown(lightbox, { key: 'ArrowRight' });
    expect(within(lightbox).getByText('Photo 2 of 2')).toBeInTheDocument();
    expect(within(lightbox).getByText('Showing photo 2 of 2: Live Q&A with attendees')).toBeInTheDocument();

    // Open Request removal modal
    fireEvent.click(within(lightbox).getByRole('button', { name: /Request removal/i }));
    const takedownModalTitle = await screen.findByText('Request photo removal');
    const takedownDialog = takedownModalTitle.closest('dialog')!;
    const reasonField = within(takedownDialog).getByLabelText(/Reason for removal/i);

    // Before blur/submit, aria-invalid must NOT be true
    expect(reasonField).not.toHaveAttribute('aria-invalid', 'true');

    // Too-short submit focuses field and sets aria-invalid="true"
    fireEvent.change(reasonField, { target: { value: 'Too short' } });
    fireEvent.click(within(takedownDialog).getByRole('button', { name: /Submit request/i }));
    expect(reasonField).toHaveAttribute('aria-invalid', 'true');
    expect(reasonField).toHaveFocus();

    // Valid edit clears error immediately and submits
    fireEvent.change(reasonField, {
      target: { value: 'I would prefer not to appear in the public gallery.' },
    });
    expect(reasonField).not.toHaveAttribute('aria-invalid', 'true');
    fireEvent.click(within(takedownDialog).getByRole('button', { name: /Submit request/i }));

    await screen.findByText(/Removal request submitted/i);
    expect(submitCount).toBe(1);

    // Toggle Featured filter
    fireEvent.click(screen.getByRole('button', { name: 'Featured' }));
    await waitFor(() => {
      expect(requestedUrls.some((u) => u.includes('featured_only=true'))).toBe(true);
    });
    expect(container.querySelectorAll('[style]').length).toBe(0);
  });
});

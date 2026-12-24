import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { AppShell } from '../layout/AppShell';
import { RequireAuth } from '../layout/Guards';
import { UserAvatar } from '../ui/UserAvatar';
import { AuthProvider, useAuth } from '../../context/AuthContext';
import { apiFetch, ApiError, uploadAvatarFile } from '../../lib/api';
import {
  clearAvatarCache,
  clearPendingAvatarAttempt,
  loadPendingAvatarAttempt,
  savePendingAvatarAttempt,
} from '../../lib/avatarCache';
import { clearCsrfToken, getCachedCsrfToken, setCsrfToken } from '../../lib/csrf';
import { AccountPage } from '../../pages/me/AccountPage';
import { EmailOwnershipConfirmPage } from '../../pages/me/EmailOwnershipConfirmPage';
import type { AvatarView, UserView } from '../../types/api';

const UUID_V4_RE =
  /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;

function makeAvatar(id = 'av-1'): AvatarView {
  return {
    id,
    url: `/api/v1/users/user-1/avatar/${id}`,
    content_type: 'image/webp',
    width: 512,
    height: 512,
    size_bytes: 24_576,
    updated_at: '2026-11-16T05:00:00Z',
  };
}

function makeUser(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'user-1',
    email: 'lan.nguyen@example.com',
    name: 'Nguyễn Lan',
    role: 'user',
    status: 'active',
    email_verified: true,
    created_at: '2026-11-16T03:00:00Z',
    email_ownership: { status: 'unproven', verified_at: null },
    verification: {
      status: 'verified',
      method: 'admin_manual',
      verified_at: '2026-11-16T04:00:00Z',
    },
    avatar_version: '0',
    avatar: null,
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

interface MockXhrRecord {
  method: string;
  url: string;
  headers: Record<string, string>;
  body: unknown;
  aborted: boolean;
  xhr: MockXMLHttpRequest;
}

class MockXMLHttpRequest {
  static instances: MockXhrRecord[] = [];
  static handler: ((rec: MockXhrRecord) => void) | null = null;

  status = 0;
  withCredentials = false;
  responseText = '';
  upload = {
    onprogress: null as ((evt: ProgressEvent) => void) | null,
    onload: null as (() => void) | null,
  };
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  ontimeout: (() => void) | null = null;
  onabort: (() => void) | null = null;

  private responseHeaders: Record<string, string> = {};
  private record: MockXhrRecord | null = null;

  open(method: string, url: string) {
    this.record = {
      method,
      url,
      headers: {},
      body: null,
      aborted: false,
      xhr: this,
    };
  }

  setRequestHeader(key: string, value: string) {
    if (this.record) {
      this.record.headers[key] = value;
    }
  }

  getResponseHeader(name: string): string | null {
    const lower = name.toLowerCase();
    for (const [k, v] of Object.entries(this.responseHeaders)) {
      if (k.toLowerCase() === lower) return v;
    }
    return null;
  }

  send(body: unknown) {
    if (!this.record) return;
    this.record.body = body;
    MockXMLHttpRequest.instances.push(this.record);
    MockXMLHttpRequest.handler?.(this.record);
  }

  abort() {
    if (this.record) {
      this.record.aborted = true;
    }
    this.onabort?.();
  }

  emitProgress(loaded: number, total: number) {
    this.upload.onprogress?.({
      lengthComputable: true,
      loaded,
      total,
    } as ProgressEvent);
    if (loaded >= total) {
      this.upload.onload?.();
    }
  }

  emitLoad(status: number, jsonBody: unknown, headers: Record<string, string> = {}) {
    this.status = status;
    this.responseHeaders = headers;
    this.responseText = typeof jsonBody === 'string' ? jsonBody : JSON.stringify(jsonBody);
    this.onload?.();
  }

  emitError() {
    this.onerror?.();
  }
}

const originalXhr = globalThis.XMLHttpRequest;
const originalCreateObjectURL = URL.createObjectURL;
const originalRevokeObjectURL = URL.revokeObjectURL;

let blobCounter = 0;

function installBlobMocks() {
  blobCounter = 0;
  URL.createObjectURL = vi.fn(() => `blob:test-url-${++blobCounter}`);
  URL.revokeObjectURL = vi.fn();
}

function LocationSpy() {
  const loc = useLocation();
  return (
    <div data-testid="location-spy" data-search={loc.search} data-pathname={loc.pathname} />
  );
}

describe('v1.5 Avatar cache, AvatarEditor recovery, EmailOwnership & Auth sync', () => {
  beforeEach(() => {
    clearCsrfToken();
    clearAvatarCache();
    clearPendingAvatarAttempt();
    MockXMLHttpRequest.instances = [];
    MockXMLHttpRequest.handler = null;
    installBlobMocks();
    globalThis.XMLHttpRequest = MockXMLHttpRequest as unknown as typeof XMLHttpRequest;
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    clearCsrfToken();
    clearAvatarCache();
    clearPendingAvatarAttempt();
    globalThis.XMLHttpRequest = originalXhr;
    URL.createObjectURL = originalCreateObjectURL;
    URL.revokeObjectURL = originalRevokeObjectURL;
  });

  it('refreshes CSRF and retries the same avatar upload only once', async () => {
    setCsrfToken('a.stale-token');
    const refresh = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(JSON.stringify({ csrf_token: 'a.fresh-token' })),
    );
    MockXMLHttpRequest.handler = ({ xhr }) => xhr.emitLoad(403, { error: 'csrf_invalid' });
    const outcome = await uploadAvatarFile({
      file: new File(['image'], 'avatar.png', { type: 'image/png' }),
      avatarVersion: '2',
      attemptId: 'same-attempt',
    });

    expect(outcome).toMatchObject({ kind: 'forbidden', error: { code: 'csrf_invalid' } });
    expect(refresh).toHaveBeenCalledTimes(1);
    expect(MockXMLHttpRequest.instances).toHaveLength(2);
    const [first, second] = MockXMLHttpRequest.instances;
    expect(second.headers).toEqual({ ...first.headers, 'X-CSRF-Token': 'a.fresh-token' });
    expect((second.body as FormData).get('file')).toMatchObject({ name: 'avatar.png' });
  });

  it('never retries PUT/DELETE avatar, abandon, or email-ownership POSTs in apiFetch (TC-AV-15)', async () => {
    setCsrfToken('csrf-1');
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async () => {
      return new Response(JSON.stringify({ error: 'service_unavailable' }), {
        status: 503,
        headers: { 'Retry-After': '0' },
      });
    });

    await expect(
      apiFetch('/api/v1/me/avatar', { method: 'PUT', retryOnTransient: true, maxAttempts: 3 }),
    ).rejects.toBeInstanceOf(ApiError);
    await expect(
      apiFetch('/api/v1/me/avatar', { method: 'DELETE', retryOnTransient: true, maxAttempts: 3 }),
    ).rejects.toBeInstanceOf(ApiError);
    await expect(
      apiFetch('/api/v1/me/avatar/uploads/11111111-1111-4111-8111-111111111111/abandon', {
        method: 'POST',
        retryOnTransient: true,
        maxAttempts: 3,
      }),
    ).rejects.toBeInstanceOf(ApiError);
    await expect(
      apiFetch('/api/v1/me/email-ownership/requests', {
        method: 'POST',
        body: { current_password: 'Password12345!' },
        retryOnTransient: true,
        maxAttempts: 3,
      }),
    ).rejects.toBeInstanceOf(ApiError);
    await expect(
      apiFetch('/api/v1/me/email-ownership/confirm', {
        method: 'POST',
        body: { token: 'abc' },
        retryOnTransient: true,
        maxAttempts: 3,
      }),
    ).rejects.toBeInstanceOf(ApiError);

    expect(fetchMock).toHaveBeenCalledTimes(5);

    // API-61 status GET uses normal transient retry
    fetchMock.mockReset();
    fetchMock
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ error: 'service_unavailable' }), {
          status: 503,
          headers: { 'Retry-After': '0' },
        }),
      )
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            attempt_id: '11111111-1111-4111-8111-111111111111',
            status: 'pending',
            retired_reason: null,
            avatar_version: '0',
            avatar: null,
          }),
          { status: 200 },
        ),
      );

    const status = await apiFetch('/api/v1/me/avatar/uploads/11111111-1111-4111-8111-111111111111');
    expect((status as { status: string }).status).toBe('pending');
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });

  it('deduplicates, caps concurrent avatar fetches at 4, revokes on replacement/logout, and handles errors once (TC-AV-08)', async () => {
    setCsrfToken('csrf-cache');

    let activeFetches = 0;
    let peakFetches = 0;
    const resolvers: Array<() => void> = [];

    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.includes('fail-av')) {
        return new Response('missing', { status: 404 });
      }
      activeFetches += 1;
      peakFetches = Math.max(peakFetches, activeFetches);
      await new Promise<void>((resolve) => {
        resolvers.push(() => {
          activeFetches -= 1;
          resolve();
        });
      });
      return new Response('webp-bytes', {
        status: 200,
        headers: { 'Content-Type': 'image/webp' },
      });
    });

    // Render 2 identical avatars + 7 more distinct avatars (9 distinct, 10 components)
    const avatars = Array.from({ length: 8 }, (_, idx) => ({
      id: `av-${idx}`,
      url: `/api/v1/users/u-${idx}/avatar/av-${idx}`,
      content_type: 'image/webp',
      width: 128,
      height: 128,
      size_bytes: 1000,
      updated_at: '2026-11-16T05:00:00Z',
    }));

    const { rerender, unmount } = render(
      <div>
        <UserAvatar avatar={avatars[0]} name="User Zero" decorative />
        <UserAvatar avatar={avatars[0]} name="User Zero" />
        {avatars.slice(1).map((av, idx) => (
          <UserAvatar key={av.id} avatar={av} name={`User ${idx + 1}`} />
        ))}
        <UserAvatar
          avatar={{ ...avatars[0], id: 'fail-av', url: '/api/v1/users/u-fail/avatar/fail-av' }}
          name="Fail User"
        />
        <UserAvatar
          avatar={{ ...avatars[0], id: 'bad-origin', url: 'https://evil.example.com/a.webp' }}
          name="Cross Origin"
        />
      </div>,
    );

    await waitFor(() => {
      expect(resolvers.length).toBe(4);
    });
    expect(peakFetches).toBeLessThanOrEqual(4);
    expect(fetchMock).not.toHaveBeenCalledWith(
      expect.stringContaining('evil.example.com'),
      expect.anything(),
    );

    // Resolve all queued avatar fetches
    while (resolvers.length > 0) {
      await act(async () => {
        const batch = resolvers.splice(0, resolvers.length);
        batch.forEach((r) => r());
        await Promise.resolve();
      });
      await new Promise((r) => setTimeout(r, 10));
    }

    // Wait for images to render; av-0 was fetched only once (dedup!)
    await waitFor(() => {
      const imgs = document.querySelectorAll('img');
      expect(imgs.length).toBe(9);
    });

    const av0Calls = fetchMock.mock.calls.filter(([u]) => String(u).includes('/av-0'));
    expect(av0Calls).toHaveLength(1);

    // Decorative vs standalone alt text
    const imgs = Array.from(document.querySelectorAll('img'));
    expect(imgs[0].getAttribute('alt')).toBe('');
    expect(imgs[1].getAttribute('alt')).toBe('User Zero');

    // Failed avatar fell back to initials without infinite retries
    expect(screen.getByRole('img', { name: 'Fail User' })).toHaveTextContent('FU');
    const failCalls = fetchMock.mock.calls.filter(([u]) => String(u).includes('fail-av'));
    expect(failCalls).toHaveLength(1);

    // Rerender user 0 with replacement avatar -> old blob URL is revoked
    const av0Replacement: AvatarView = {
      ...avatars[0],
      id: 'av-0-new',
      url: '/api/v1/users/u-0/avatar/av-0-new',
    };
    rerender(
      <div>
        <UserAvatar avatar={av0Replacement} name="User Zero" />
      </div>,
    );
    await waitFor(() => {
      expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:test-url-1');
    });

    unmount();
    clearAvatarCache();
    expect(URL.revokeObjectURL).toHaveBeenCalled();
  });

  it('uploads avatar via XHR with If-Match & Upload-Attempt-ID, updates profile + header immediately, and deletes with 412 reconciliation (TC-AV-08, TC-AV-15)', async () => {
    setCsrfToken('csrf-user');
    const initialUser = makeUser({ avatar_version: '0', avatar: null });
    const uploadedAvatar = makeAvatar('av-new-1');
    const updatedUser = makeUser({ avatar_version: '1', avatar: uploadedAvatar });
    const deletedUser = makeUser({ avatar_version: '2', avatar: null });

    let currentServerUser = initialUser;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me' && (!init?.method || init.method === 'GET')) {
        return new Response(JSON.stringify(currentServerUser), { status: 200 });
      }
      if (url === '/api/v1/me/notification-preferences') {
        return new Response(JSON.stringify({ data: [] }), { status: 200 });
      }
      if (url === '/api/v1/users/user-1/avatar/av-new-1') {
        return new Response('img', {
          status: 200,
          headers: { 'Content-Type': 'image/webp' },
        });
      }
      if (url === '/api/v1/me/avatar' && init?.method === 'DELETE') {
        const headers = init.headers as Record<string, string>;
        expect(headers['If-Match']).toBe('"avatar-1"');
        currentServerUser = deletedUser;
        return new Response(JSON.stringify(deletedUser), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/me/profile']}>
        <AuthProvider>
          <AppShell>
            <Routes>
              <Route path="/me/profile" element={<AccountPage />} />
            </Routes>
          </AppShell>
        </AuthProvider>
      </MemoryRouter>,
    );

    const fileInput = (await screen.findByLabelText(/Choose photo/i)) as HTMLInputElement;
    expect(fileInput).toHaveAttribute('accept', 'image/jpeg,image/png,image/webp');
    expect(screen.getByText(/JPEG, PNG, or WebP · up to 2 MiB/i)).toBeInTheDocument();

    const pngFile = new File([new Uint8Array([137, 80, 78, 71])], 'portrait.png', {
      type: 'image/png',
    });
    fireEvent.change(fileInput, { target: { files: [pngFile] } });

    const saveBtn = await screen.findByRole('button', { name: /Save photo/i });
    fireEvent.click(saveBtn);

    await waitFor(() => {
      expect(MockXMLHttpRequest.instances).toHaveLength(1);
    });

    const req = MockXMLHttpRequest.instances[0];
    expect(req.method).toBe('PUT');
    expect(req.url).toBe('/api/v1/me/avatar');
    expect(req.xhr.withCredentials).toBe(true);
    expect(req.headers['X-CSRF-Token']).toBe('csrf-user');
    expect(req.headers.Authorization).toBeUndefined();
    expect(req.headers['If-Match']).toBe('"avatar-0"');
    expect(req.headers['Upload-Attempt-ID']).toMatch(UUID_V4_RE);
    expect(loadPendingAvatarAttempt('user-1')).toBe(req.headers['Upload-Attempt-ID']);

    // At 100% upload bytes, UI switches to "Processing photo..." while waiting for 200
    act(() => {
      req.xhr.emitProgress(4, 4);
    });
    expect(await screen.findByText(/Processing photo\.\.\./i)).toBeInTheDocument();

    // Complete with 200 UserView
    currentServerUser = updatedUser;
    act(() => {
      req.xhr.emitLoad(200, updatedUser, { ETag: '"avatar-1"' });
    });

    expect(await screen.findByText(/Profile photo updated/i)).toBeInTheDocument();
    expect(loadPendingAvatarAttempt('user-1')).toBeNull();

    // Both profile & AppShell header now render the authenticated blob image
    await waitFor(() => {
      const avatarImgs = document.querySelectorAll('img.user-avatar-img');
      expect(avatarImgs.length).toBeGreaterThanOrEqual(2);
    });

    // Delete avatar -> returns placeholder and revokes old blob URL
    const removeBtn = screen.getByRole('button', { name: /Delete photo/i });
    fireEvent.click(removeBtn);

    expect(await screen.findByText(/Profile photo deleted/i)).toBeInTheDocument();
    await waitFor(() => {
      expect(URL.revokeObjectURL).toHaveBeenCalled();
    });
  });

  it('handles 503 state=retired with max 1 automatic retry using a new UUID, and 412 conflict without silent overwrite (TC-AV-08, TC-AV-15)', async () => {
    setCsrfToken('csrf-retry');
    let serverUser = makeUser({ avatar_version: '2', avatar: null });
    const nextUser = makeUser({ avatar_version: '3', avatar: makeAvatar('av-3') });

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(serverUser), { status: 200 });
      }
      if (url === '/api/v1/me/notification-preferences') {
        return new Response(JSON.stringify({ data: [] }), { status: 200 });
      }
      if (url.startsWith('/api/v1/users/user-1/avatar/')) {
        return new Response('img', { status: 200, headers: { 'Content-Type': 'image/webp' } });
      }
      return new Response('{}', { status: 404 });
    });

    MockXMLHttpRequest.handler = (rec) => {
      const count = MockXMLHttpRequest.instances.length;
      if (count === 1) {
        // First attempt returns definite retired 503
        setTimeout(() => {
          rec.xhr.emitLoad(503, {
            error: 'service_unavailable',
            description: 'Storage error',
            errors: {
              upload: {
                attempt_id: rec.headers['Upload-Attempt-ID'],
                state: 'retired',
                retry: 'new_attempt',
              },
            },
          });
        }, 0);
      } else if (count === 2) {
        // Automatic retry #1 also returns retired 503 -> must STOP auto-retrying
        setTimeout(() => {
          rec.xhr.emitLoad(503, {
            error: 'service_unavailable',
            description: 'Still retired',
            errors: {
              upload: {
                attempt_id: rec.headers['Upload-Attempt-ID'],
                state: 'retired',
                retry: 'new_attempt',
              },
            },
          });
        }, 0);
      } else if (count === 3) {
        // User clicks retry -> 412 version conflict (another tab bumped version to 4)
        serverUser = makeUser({ avatar_version: '4', avatar: makeAvatar('av-4') });
        setTimeout(() => {
          rec.xhr.emitLoad(412, {
            error: 'avatar_version_conflict',
            description: 'Version mismatch',
          });
        }, 0);
      } else if (count === 4) {
        setTimeout(() => {
          rec.xhr.emitLoad(200, nextUser);
        }, 0);
      }
    };

    render(
      <MemoryRouter initialEntries={['/me/profile']}>
        <AuthProvider>
          <AccountPage />
        </AuthProvider>
      </MemoryRouter>,
    );

    const fileInput = await screen.findByLabelText(/Choose photo/i);
    const file = new File([new Uint8Array([1, 2, 3])], 'pic.webp', { type: 'image/webp' });
    fireEvent.change(fileInput, { target: { files: [file] } });

    fireEvent.click(screen.getByRole('button', { name: /Save photo/i }));

    // Stops after 1 automatic retry (2 total requests) with distinct UUIDs and same If-Match
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /Try again now/i })).toBeInTheDocument();
    });
    expect(MockXMLHttpRequest.instances).toHaveLength(2);
    expect(MockXMLHttpRequest.instances[0].headers['Upload-Attempt-ID']).not.toBe(
      MockXMLHttpRequest.instances[1].headers['Upload-Attempt-ID'],
    );
    expect(MockXMLHttpRequest.instances[1].headers['If-Match']).toBe('"avatar-2"');

    // Explicit click triggers attempt #3 -> 412 -> refetches /me (version 4) and asks confirmation, NO silent retry!
    fireEvent.click(screen.getByRole('button', { name: /Try again now/i }));
    await waitFor(() => {
      expect(screen.getByText(/changed elsewhere/i)).toBeInTheDocument();
    });
    expect(MockXMLHttpRequest.instances).toHaveLength(3);

    // Now user explicitly confirms with new version 4
    fireEvent.click(screen.getByRole('button', { name: /Confirm save/i }));
    await waitFor(() => {
      expect(MockXMLHttpRequest.instances).toHaveLength(4);
    });
    expect(MockXMLHttpRequest.instances[3].headers['If-Match']).toBe('"avatar-4"');
    expect(await screen.findByText(/Profile photo updated/i)).toBeInTheDocument();
  });

  it('calls API-60 abandon when cancelling after upload starts, and handles 409 in_progress from another tab explicitly (TC-AV-15)', async () => {
    setCsrfToken('csrf-cancel');
    const userV1 = makeUser({ avatar_version: '1', avatar: makeAvatar('av-1') });
    const abandonCalls: Array<{ url: string; ifMatch: string }> = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(userV1), { status: 200 });
      }
      if (url === '/api/v1/me/notification-preferences') {
        return new Response(JSON.stringify({ data: [] }), { status: 200 });
      }
      if (url.startsWith('/api/v1/users/user-1/avatar/')) {
        return new Response('img', { status: 200, headers: { 'Content-Type': 'image/webp' } });
      }
      if (url.endsWith('/abandon') && init?.method === 'POST') {
        const headers = init.headers as Record<string, string>;
        abandonCalls.push({ url, ifMatch: headers['If-Match'] });
        return new Response(
          JSON.stringify({
            attempt_id: url.split('/').slice(-2)[0],
            status: 'retired',
            retired_reason: 'abandoned',
            avatar_version: '2',
            avatar: userV1.avatar,
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/me/profile']}>
        <AuthProvider>
          <AccountPage />
        </AuthProvider>
      </MemoryRouter>,
    );

    const fileInput = await screen.findByLabelText(/Replace photo/i);
    const file = new File([new Uint8Array([1, 2, 3])], 'new.jpg', { type: 'image/jpeg' });
    fireEvent.change(fileInput, { target: { files: [file] } });
    fireEvent.click(screen.getByRole('button', { name: /Save photo/i }));

    await waitFor(() => {
      expect(MockXMLHttpRequest.instances).toHaveLength(1);
    });
    const inFlightAttempt = MockXMLHttpRequest.instances[0].headers['Upload-Attempt-ID'];

    // Cancel after XHR started -> must abort XHR AND call API-60 abandon
    fireEvent.click(screen.getByRole('button', { name: /Cancel/i }));

    await waitFor(() => {
      expect(abandonCalls).toHaveLength(1);
    });
    expect(abandonCalls[0].url).toBe(`/api/v1/me/avatar/uploads/${inFlightAttempt}/abandon`);
    expect(abandonCalls[0].ifMatch).toBe('"avatar-1"');
    expect(loadPendingAvatarAttempt('user-1')).toBeNull();

    // Now test 409 avatar_upload_in_progress from another tab (different attempt_id)
    const otherAttemptId = 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa';
    MockXMLHttpRequest.handler = (rec) => {
      setTimeout(() => {
        rec.xhr.emitLoad(409, {
          error: 'avatar_upload_in_progress',
          description: 'Pending upload exists',
          errors: {
            upload: {
              attempt_id: otherAttemptId,
              upload_expires_at: '2026-11-16T06:00:00Z',
            },
          },
        });
      }, 0);
    };

    fireEvent.click(screen.getByRole('button', { name: /Save photo/i }));

    expect(await screen.findByText(/photo upload from another session or tab is still incomplete/i)).toBeInTheDocument();
    // Must NOT have auto-abandoned the other tab's attempt!
    expect(abandonCalls).toHaveLength(1);

    const abandonOtherBtn = screen.getByRole('button', { name: /Cancel pending upload/i });
    fireEvent.click(abandonOtherBtn);

    await waitFor(() => {
      expect(abandonCalls).toHaveLength(2);
    });
    expect(abandonCalls[1].url).toBe(`/api/v1/me/avatar/uploads/${otherAttemptId}/abandon`);
    expect(abandonCalls[1].ifMatch).toBe('"avatar-2"');
  });

  it('recovers persisted Upload-Attempt-ID across reload with bounded 2-loop 412 limit (TC-AV-15)', async () => {
    setCsrfToken('csrf-reload');
    const savedAttempt = 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb';
    savePendingAvatarAttempt(savedAttempt, 'user-1');

    const userV0 = makeUser({ avatar_version: '0', avatar: null });
    let abandonCount = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(userV0), { status: 200 });
      }
      if (url === '/api/v1/me/notification-preferences') {
        return new Response(JSON.stringify({ data: [] }), { status: 200 });
      }
      if (url === `/api/v1/me/avatar/uploads/${savedAttempt}`) {
        return new Response(
          JSON.stringify({
            attempt_id: savedAttempt,
            status: 'pending',
            retired_reason: null,
            avatar_version: '0',
            avatar: null,
          }),
          { status: 200 },
        );
      }
      if (url === `/api/v1/me/avatar/uploads/${savedAttempt}/abandon` && init?.method === 'POST') {
        abandonCount += 1;
        return new Response(JSON.stringify({ error: 'avatar_version_conflict' }), { status: 412 });
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/me/profile']}>
        <AuthProvider>
          <AccountPage />
        </AuthProvider>
      </MemoryRouter>,
    );

    // Bounded to max 2 loops, stops cleanly, retains attemptId, offers "Check again", disables upload
    await waitFor(() => {
      expect(abandonCount).toBe(2);
    });
    expect(await screen.findByRole('button', { name: /Check again/i })).toBeInTheDocument();
    expect(loadPendingAvatarAttempt('user-1')).toBe(savedAttempt);
    expect(screen.getByLabelText(/Choose photo/i)).toBeDisabled();
  });

  it('prevents stale focus GET /me from overwriting newer avatar mutation and clears blob cache on 401 (TC-AV-08)', async () => {
    setCsrfToken('csrf-focus');
    const v0User = makeUser({ avatar_version: '0', avatar: null });
    const v1User = makeUser({ avatar_version: '1', avatar: makeAvatar('av-fresh') });

    let resolveStaleGet: ((res: Response) => void) | null = null;
    let meCalls = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        meCalls += 1;
        if (meCalls === 1) {
          return new Response(JSON.stringify(v0User), { status: 200 });
        }
        // Focus GET stays pending while mutation completes
        return new Promise<Response>((resolve) => {
          resolveStaleGet = resolve;
        });
      }
      if (url === '/api/v1/users/user-1/avatar/av-fresh') {
        return new Response('webp', {
          status: 200,
          headers: { 'Content-Type': 'image/webp' },
        });
      }
      // Sign-out clears local state only after the server confirmed it (ADR-multi-account 3.9.4).
      if (url === '/api/v1/auth/logout') return new Response(null, { status: 204 });
      return new Response('{}', { status: 404 });
    });

    function SyncHarness() {
      const { user, setUserDirectly, logout } = useAuth();
      return (
        <div>
          <span data-testid="ver">{user?.avatar_version ?? 'none'}</span>
          <UserAvatar avatar={user?.avatar ?? null} name={user?.name ?? 'User'} />
          <button type="button" onClick={() => setUserDirectly(v1User)}>
            ApplyMutation
          </button>
          <button type="button" onClick={logout}>
            DoLogout
          </button>
        </div>
      );
    }

    render(
      <AuthProvider>
        <SyncHarness />
      </AuthProvider>,
    );

    await waitFor(() => {
      expect(screen.getByTestId('ver')).toHaveTextContent('0');
    });
    // Flush passive effects before triggering window focus.
    await act(async () => {});

    // Trigger window focus -> starts stale GET /me
    act(() => {
      window.dispatchEvent(new Event('focus'));
    });
    await waitFor(() => {
      expect(resolveStaleGet).not.toBeNull();
    });

    // Mutation completes before stale GET returns
    fireEvent.click(screen.getByRole('button', { name: 'ApplyMutation' }));
    expect(screen.getByTestId('ver')).toHaveTextContent('1');

    await waitFor(() => {
      expect(document.querySelector('img.user-avatar-img')).not.toBeNull();
    });

    // Now stale GET returns v0User -> must NOT overwrite v1User!
    await act(async () => {
      resolveStaleGet?.(new Response(JSON.stringify(v0User), { status: 200 }));
      await Promise.resolve();
    });
    expect(screen.getByTestId('ver')).toHaveTextContent('1');

    // Logout revokes blob URLs and clears user
    fireEvent.click(screen.getByRole('button', { name: 'DoLogout' }));
    await waitFor(() => {
      expect(screen.getByTestId('ver')).toHaveTextContent('none');
    });
    expect(URL.revokeObjectURL).toHaveBeenCalled();

    // Verify 401 from apiFetch also clears CSRF cache, leaves Web Storage empty, and clears avatar cache
    setCsrfToken('csrf-expiring');
    vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      new Response(JSON.stringify({ error: 'unauthorized', description: 'Expired' }), {
        status: 401,
      }),
    );
    await act(async () => {
      await expect(apiFetch('/api/v1/me/registrations')).rejects.toBeInstanceOf(ApiError);
    });
    expect(getCachedCsrfToken()).toBeNull();
    expect(sessionStorage.getItem('eventhub_access_token')).toBeNull();
  });

  it('handles EmailOwnershipSection requests without logging out on wrong password and EmailOwnershipConfirmPage token scrub + explicit confirm (TC-OWN-03)', async () => {
    setCsrfToken('csrf-own');
    let currentUser = makeUser({ email_ownership: { status: 'unproven', verified_at: null } });
    const confirmedUser = makeUser({
      email_ownership: { status: 'proven', verified_at: '2026-11-16T06:30:00Z' },
    });

    const confirmBodies: unknown[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(currentUser), { status: 200 });
      }
      if (url === '/api/v1/me/notification-preferences') {
        return new Response(JSON.stringify({ data: [] }), { status: 200 });
      }
      if (url === '/api/v1/me/email-ownership/requests' && init?.method === 'POST') {
        const body = JSON.parse(String(init.body)) as { current_password: string };
        if (body.current_password === 'wrong-password') {
          return new Response(
            JSON.stringify({
              error: 'invalid_credentials',
              description: 'Incorrect password.',
            }),
            { status: 401 },
          );
        }
        return new Response(
          JSON.stringify({
            message: 'If the request is valid, verification instructions will be sent to the registered email.',
          }),
          { status: 202 },
        );
      }
      if (url === '/api/v1/me/email-ownership/confirm' && init?.method === 'POST') {
        confirmBodies.push(JSON.parse(String(init.body)));
        currentUser = confirmedUser;
        return new Response(
          JSON.stringify({
            email_ownership: confirmedUser.email_ownership,
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const accountView = render(
      <MemoryRouter initialEntries={['/me/profile/notifications']}>
        <AuthProvider>
          <AccountPage />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText(/Email ownership not verified/i)).toBeInTheDocument();

    const pwInput = screen.getByLabelText(/Current password to verify this request/i);
    fireEvent.change(pwInput, { target: { value: 'wrong-password' } });
    fireEvent.click(screen.getByRole('button', { name: /Send email ownership verification link/i }));

    // 401 invalid_credentials shows error AND keeps user signed in!
    expect(await screen.findByText(/email or password is incorrect/i)).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Email & notifications' })).toBeInTheDocument();

    fireEvent.change(pwInput, { target: { value: 'correct-password-123' } });
    fireEvent.click(screen.getByRole('button', { name: /Send email ownership verification link/i }));
    expect(await screen.findByText(/verification instructions will be sent/i)).toBeInTheDocument();
    accountView.unmount();

    // Now test /me/email-ownership?token=...
    render(
      <MemoryRouter initialEntries={['/me/email-ownership?token=tok_43_chars_secret_value']}>
        <AuthProvider>
          <LocationSpy />
          <Routes>
            <Route
              path="/me/email-ownership"
              element={
                <RequireAuth>
                  <EmailOwnershipConfirmPage />
                </RequireAuth>
              }
            />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    const confirmBtn = await screen.findByRole('button', { name: /Confirm email ownership/i });
    // Token removed from URL query immediately & no auto-submit before click
    await waitFor(() => {
      expect(screen.getByTestId('location-spy')).toHaveAttribute('data-search', '');
    });
    expect(confirmBodies).toHaveLength(0);

    fireEvent.click(confirmBtn);
    await waitFor(() => {
      expect(confirmBodies).toEqual([{ token: 'tok_43_chars_secret_value' }]);
    });
    expect(
      (await screen.findAllByText(/Email ownership verified/i)).length,
    ).toBeGreaterThan(0);
    // Timestamp formatted in Vietnam time with no raw timezone label
    expect(document.body.textContent).toContain('11/16/2026, 01:30 PM');
    expect(document.body.textContent).not.toMatch(/Asia\/Ho_Chi_Minh|\bUTC\b|GMT\+7|\bICT\b/);
  });

  it('points every Back to account link at the account page and its email ownership card (BUG-09)', async () => {
    setCsrfToken('csrf-own-links');
    const user = makeUser({ email_ownership: { status: 'unproven', verified_at: null } });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') return new Response(JSON.stringify(user), { status: 200 });
      if (url === '/api/v1/me/notification-preferences') return new Response(JSON.stringify({ data: [] }), { status: 200 });
      return new Response('{}', { status: 404 });
    });

    // No token: the link goes to the email ownership card of the account page.
    const noToken = render(
      <MemoryRouter initialEntries={['/me/email-ownership']}>
        <AuthProvider>
          <EmailOwnershipConfirmPage />
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByRole('link', { name: 'Back to account' })).toHaveAttribute(
      'href',
      '/settings/notifications#email-ownership',
    );
    noToken.unmount();

    // The legacy anchor is on the Email & notifications page.
    render(
      <MemoryRouter initialEntries={['/me/profile/notifications#email-ownership']}>
        <AuthProvider>
          <AccountPage />
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByText(/Email ownership not verified/i)).toBeInTheDocument();
    expect(document.getElementById('email-ownership')).not.toBeNull();
    expect(document.getElementById('email-change')).not.toBeNull();
  });

  it('redirects unauthenticated /me/email-ownership?token=... visitors to /login preserving target', async () => {
    clearCsrfToken();
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(JSON.stringify({ error: 'unauthorized' }), { status: 401 }),
    );

    function LoginProbe() {
      const loc = useLocation();
      const from = (loc.state as { from?: string } | null)?.from ?? '';
      return <div data-testid="login-probe" data-from={from}>Login Redirected</div>;
    }

    render(
      <MemoryRouter initialEntries={['/me/email-ownership?token=abc123']}>
        <AuthProvider>
          <Routes>
            <Route
              path="/me/email-ownership"
              element={
                <RequireAuth>
                  <EmailOwnershipConfirmPage />
                </RequireAuth>
              }
            />
            <Route path="/login" element={<LoginProbe />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    const probe = await screen.findByTestId('login-probe');
    expect(probe).toHaveTextContent('Login Redirected');
    expect(probe).toHaveAttribute('data-from', '/me/email-ownership?token=abc123');
  });
});

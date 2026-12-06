import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import * as api from '../../lib/api';
import {
  clearAvatarCache,
  clearPendingAvatarAttempt,
  loadPendingAvatarAttempt,
  savePendingAvatarAttempt,
} from '../../lib/avatarCache';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { AvatarView, UserView } from '../../types/api';
import { AvatarEditor } from './AvatarEditor';

function makeAvatar(id = 'av-1'): AvatarView {
  return {
    id,
    url: `/api/v1/users/user-1/avatar/${id}`,
    content_type: 'image/webp',
    width: 256,
    height: 256,
    size_bytes: 18_432,
    updated_at: '2026-11-17T08:00:00Z',
  };
}

function makeUser(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'user-1',
    email: 'lan@example.com',
    name: 'Nguyễn Lan',
    role: 'user',
    status: 'active',
    email_verified: true,
    created_at: '2026-11-01T00:00:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-11-01T00:00:00Z' },
    verification: { status: 'verified', method: 'email_link', verified_at: '2026-11-01T00:00:00Z' },
    pending_email_change: null,
    avatar_version: '1',
    avatar: null,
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

describe('AvatarEditor characterization suite', () => {
  const originalCreateObjectURL = URL.createObjectURL;
  const originalRevokeObjectURL = URL.revokeObjectURL;

  beforeEach(() => {
    clearCsrfToken();
    clearAvatarCache();
    clearPendingAvatarAttempt();
    vi.restoreAllMocks();
    URL.createObjectURL = vi.fn(() => 'blob:avatar-preview');
    URL.revokeObjectURL = vi.fn();
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    clearAvatarCache();
    clearPendingAvatarAttempt();
    URL.createObjectURL = originalCreateObjectURL;
    URL.revokeObjectURL = originalRevokeObjectURL;
  });

  it('rejects > 2 MiB and unsupported MIME files, and previews valid PNG/JPEG/WebP selection', async () => {
    setCsrfToken('csrf-user');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(makeUser()), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <AuthProvider>
        <MemoryRouter>
          <AvatarEditor />
        </MemoryRouter>
      </AuthProvider>,
    );

    const fileInput = await screen.findByLabelText(/Choose photo/);

    // Unsupported MIME type
    const badFile = new File(['<svg></svg>'], 'icon.svg', { type: 'image/svg+xml' });
    fireEvent.change(fileInput, { target: { files: [badFile] } });
    expect(await screen.findByText(/Only JPEG, PNG, or WebP image files are accepted/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save photo' })).toBeNull();

    // Oversize > 2 MiB
    const hugeFile = new File([new Uint8Array(2 * 1024 * 1024 + 1)], 'huge.png', {
      type: 'image/png',
    });
    fireEvent.change(fileInput, { target: { files: [hugeFile] } });
    expect(await screen.findByText(/exceeds the maximum file size of 2 MiB/)).toBeInTheDocument();

    // Valid image creates preview URL and exposes Save photo button
    const goodFile = new File([new Uint8Array(1024)], 'photo.webp', { type: 'image/webp' });
    fireEvent.change(fileInput, { target: { files: [goodFile] } });
    expect(await screen.findByRole('button', { name: 'Save photo' })).toBeInTheDocument();
    expect(screen.getByText(/photo\.webp/)).toBeInTheDocument();
    expect(URL.createObjectURL).toHaveBeenCalledWith(goodFile);
  });

  it('uploads with progress and reconciles pending attempts on mount', async () => {
    setCsrfToken('csrf-user');
    const pendingAttemptId = '11111111-1111-4111-8111-111111111111';
    savePendingAvatarAttempt(pendingAttemptId, 'user-1');

    const updatedUser = makeUser({ avatar_version: '2', avatar: makeAvatar('av-2') });
    let currentUser = makeUser();

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(currentUser), { status: 200 });
      }
      if (url.startsWith(`/api/v1/me/avatar/uploads/${pendingAttemptId}`)) {
        currentUser = updatedUser;
        return new Response(
          JSON.stringify({
            attempt_id: pendingAttemptId,
            status: 'active',
            avatar_version: '2',
            avatar: makeAvatar('av-2'),
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const uploadSpy = vi.spyOn(api, 'uploadAvatarFile').mockImplementation(async (opts) => {
      opts.onProgress?.(65);
      await Promise.resolve();
      return { kind: 'success', user: updatedUser, etag: '"avatar-2"' };
    });

    render(
      <AuthProvider>
        <MemoryRouter>
          <AvatarEditor />
        </MemoryRouter>
      </AuthProvider>,
    );

    expect(
      await screen.findByText('The profile photo from the previous upload was saved.'),
    ).toBeInTheDocument();
    expect(loadPendingAvatarAttempt('user-1')).toBeNull();

    const fileInput = await screen.findByLabelText(/Replace photo/);
    const nextFile = new File([new Uint8Array(2048)], 'avatar.png', { type: 'image/png' });
    fireEvent.change(fileInput, { target: { files: [nextFile] } });

    fireEvent.click(screen.getByRole('button', { name: 'Save photo' }));
    await waitFor(() => {
      expect(uploadSpy).toHaveBeenCalledTimes(1);
    });
    expect(await screen.findByText('Profile photo updated.')).toBeInTheDocument();
  });

  it('handles 412 conflict refresh on removal and completes subsequent deletion', async () => {
    setCsrfToken('csrf-user');
    let currentVersion = '1';
    const currentAvatar = makeAvatar('av-1');

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      if (url === '/api/v1/me' && method === 'GET') {
        return new Response(
          JSON.stringify(makeUser({ avatar_version: currentVersion, avatar: currentAvatar })),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/avatar' && method === 'DELETE') {
        const headers = new Headers(init?.headers);
        if (headers.get('If-Match') === '"avatar-1"') {
          currentVersion = '2';
          return new Response(
            JSON.stringify({ error: 'avatar_version_conflict', description: 'Stale' }),
            { status: 412 },
          );
        }
        return new Response(
          JSON.stringify(makeUser({ avatar_version: '3', avatar: null })),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <AuthProvider>
        <MemoryRouter>
          <AvatarEditor />
        </MemoryRouter>
      </AuthProvider>,
    );

    const removeBtn = await screen.findByRole('button', { name: 'Delete photo' });
    fireEvent.click(removeBtn);

    expect(
      await screen.findByRole('button', { name: 'Confirm deletion' }),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Confirm deletion' }));
    expect(await screen.findByText('Profile photo deleted.')).toBeInTheDocument();
  });
});

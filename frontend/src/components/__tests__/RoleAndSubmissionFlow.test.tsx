import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AppRoutes } from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { SlideUploader } from '../submissions/SlideUploader';
import { clearSession, saveSession } from '../../lib/storage';

describe('Role guards & slide uploader security', () => {
  beforeEach(() => {
    clearSession();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('shows Admin nav for admin role only and hides legacy speaker/host management links', async () => {
    saveSession('admin-token', 3600);
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.startsWith('/api/v1/me')) {
        return new Response(
          JSON.stringify({
            id: 'u1',
            email: 'admin@example.com',
            name: 'Admin User',
            role: 'admin',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      return new Response(
        JSON.stringify({
          data: [],
          meta: { page: 1, page_size: 12, total_pages: 0, total_items: 0 },
        }),
        { status: 200 },
      );
    });

    render(
      <MemoryRouter initialEntries={['/events']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByText('Quản trị')).toBeInTheDocument();
    });
    expect(screen.getByText('Tham gia của tôi')).toBeInTheDocument();
    expect(screen.queryByText(/Sự kiện của tôi/i)).not.toBeInTheDocument();
  });

  it('uploads slide directly to presigned URL via XHR without Authorization header', async () => {
    saveSession('speaker-jwt', 3600);
    const setRequestHeaderSpy = vi.fn();

    class MockXHR {
      upload: { onprogress: ((e: ProgressEvent) => void) | null } = { onprogress: null };
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      onabort: (() => void) | null = null;
      status = 200;
      open = vi.fn();
      setRequestHeader = setRequestHeaderSpy;
      abort = vi.fn();
      send = vi.fn(() => {
        this.onload?.();
      });
    }

    vi.stubGlobal('XMLHttpRequest', MockXHR as unknown as typeof XMLHttpRequest);

    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith('/files') && init?.method === 'POST') {
        return new Response(
          JSON.stringify({
            file: {
              id: 'file-1',
              status: 'pending',
              original_filename: 'talk.pdf',
              file_kind: 'pdf',
              content_type: 'application/pdf',
              size_bytes: 100,
              completed_at: null,
            },
            upload: {
              method: 'PUT',
              url: 'https://storage.example.test/bucket/talk.pdf?sig=abc',
              headers: { 'Content-Type': 'application/pdf', Authorization: 'should-be-stripped' },
              expires_at: '2026-12-01T00:00:00Z',
            },
          }),
          { status: 201 },
        );
      }
      if (url.endsWith('/files/file-1/complete') && init?.method === 'POST') {
        return new Response(
          JSON.stringify({
            id: 'file-1',
            status: 'active',
            original_filename: 'talk.pdf',
            file_kind: 'pdf',
            content_type: 'application/pdf',
            size_bytes: 100,
            completed_at: '2026-11-15T10:00:00Z',
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const onChanged = vi.fn();
    render(
      <SlideUploader
        submissionId="sub-1"
        activeFile={null}
        canManageFiles={true}
        onChanged={onChanged}
      />,
    );

    const input = screen.getByLabelText(/Tải lên tệp slide/i);
    const pdf = new File([new Uint8Array(100)], 'talk.pdf', { type: 'application/pdf' });
    fireEvent.change(input, { target: { files: [pdf] } });

    const btn = screen.getByRole('button', { name: /Tải slide lên/i });
    fireEvent.click(btn);

    await waitFor(() => {
      expect(onChanged).toHaveBeenCalledTimes(1);
    });

    expect(setRequestHeaderSpy).toHaveBeenCalledWith('Content-Type', 'application/pdf');
    expect(setRequestHeaderSpy).not.toHaveBeenCalledWith('Authorization', expect.anything());
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/me/speaker-submissions/sub-1/files',
      expect.anything(),
    );
  });
});

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AppRoutes } from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { SlideUploader } from '../submissions/SlideUploader';
import { AdminUsersPage } from '../../pages/admin/AdminUsersPage';
import { AdminEventDetailPage } from '../../pages/admin/AdminEventDetailPage';
import { AdminReviewQueuePage } from '../../pages/admin/AdminReviewQueuePage';
import { AdminSubmissionDetailPage } from '../../pages/admin/AdminSubmissionDetailPage';
import { MyParticipationsPage } from '../../pages/me/MyParticipationsPage';
import { MySubmissionDetailPage } from '../../pages/me/MySubmissionDetailPage';
import { ApiError } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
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

    const accountMenu = await screen.findByRole('button', { name: 'Mở menu tài khoản' });
    fireEvent.pointerDown(accountMenu, { button: 0, ctrlKey: false });
    expect(await screen.findByText('Quản trị')).toBeInTheDocument();
    expect(screen.getByText('Vé của tôi')).toBeInTheDocument();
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

  it('shows "Xác minh lại" ONLY after transient 503/500 of API-27 and calls API-27 on same file_id (error -> verifying)', async () => {
    saveSession('speaker-jwt', 3600);

    class MockXHR {
      upload: { onprogress: ((e: ProgressEvent) => void) | null } = { onprogress: null };
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      ontimeout: (() => void) | null = null;
      onabort: (() => void) | null = null;
      status = 200;
      open = vi.fn();
      setRequestHeader = vi.fn();
      abort = vi.fn();
      send = vi.fn(() => {
        this.onload?.();
      });
    }
    vi.stubGlobal('XMLHttpRequest', MockXHR as unknown as typeof XMLHttpRequest);

    let initCalls = 0;
    let completeCalls = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith('/files') && init?.method === 'POST') {
        initCalls += 1;
        return new Response(
          JSON.stringify({
            file: {
              id: `file-${initCalls}`,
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
              headers: { 'Content-Type': 'application/pdf' },
              expires_at: '2026-12-01T00:00:00Z',
            },
          }),
          { status: 201 },
        );
      }
      if (url.endsWith('/files/file-1/complete') && init?.method === 'POST') {
        completeCalls += 1;
        // First 3 attempts (auto-retries of initial upload) return 503 with Retry-After: 0.
        if (completeCalls <= 3) {
          return new Response(
            JSON.stringify({ error: 'service_unavailable', description: 'Busy' }),
            { status: 503, headers: { 'Retry-After': '0' } },
          );
        }
        // Fourth attempt (user clicked "Xác minh lại") returns 500 with x-request-id.
        if (completeCalls === 4) {
          return new Response(
            JSON.stringify({ error: 'internal_server_error', description: 'Internal Server Error' }),
            { status: 500, headers: { 'x-request-id': 'req-trace-500' } },
          );
        }
        // Fifth attempt (second "Xác minh lại") succeeds.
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
    fireEvent.click(screen.getByRole('button', { name: /Tải slide lên/i }));

    // After 503 auto-retries exhaust, "Xác minh lại" is rendered.
    const reverifyBtn = await screen.findByRole('button', { name: /^Xác minh lại$/i });
    expect(initCalls).toBe(1);
    expect(completeCalls).toBe(3);

    // Clicking "Xác minh lại" calls API-27 on file-1 without re-initing; 500 still keeps "Xác minh lại".
    fireEvent.click(reverifyBtn);
    await waitFor(() => {
      expect(screen.getByText(/req-trace-500/)).toBeInTheDocument();
    });
    expect(initCalls).toBe(1);
    expect(completeCalls).toBe(4);
    expect(screen.getByRole('button', { name: /^Xác minh lại$/i })).toBeInTheDocument();

    // Clicking "Xác minh lại" again succeeds without calling init.
    fireEvent.click(screen.getByRole('button', { name: /^Xác minh lại$/i }));
    await waitFor(() => {
      expect(onChanged).toHaveBeenCalledTimes(1);
    });
    expect(initCalls).toBe(1);
    expect(completeCalls).toBe(5);
  });

  it('disables "Xác minh lại" during 503 Retry-After countdown and enables once expired', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      saveSession('speaker-jwt', 3600);

      class MockXHR {
        upload: { onprogress: ((e: ProgressEvent) => void) | null } = { onprogress: null };
        onload: (() => void) | null = null;
        onerror: (() => void) | null = null;
        ontimeout: (() => void) | null = null;
        onabort: (() => void) | null = null;
        status = 200;
        open = vi.fn();
        setRequestHeader = vi.fn();
        abort = vi.fn();
        send = vi.fn(() => {
          this.onload?.();
        });
      }
      vi.stubGlobal('XMLHttpRequest', MockXHR as unknown as typeof XMLHttpRequest);

      let completeCalls = 0;
      vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
        const url = typeof input === 'string' ? input : input.toString();
        if (url.endsWith('/files') && init?.method === 'POST') {
          return new Response(
            JSON.stringify({
              file: {
                id: 'file-cd',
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
                headers: { 'Content-Type': 'application/pdf' },
              },
            }),
            { status: 201 },
          );
        }
        if (url.endsWith('/files/file-cd/complete') && init?.method === 'POST') {
          completeCalls += 1;
          if (completeCalls <= 3) {
            return new Response(
              JSON.stringify({ error: 'service_unavailable', description: 'Busy' }),
              { status: 503, headers: { 'Retry-After': completeCalls === 3 ? '2' : '0' } },
            );
          }
          return new Response(
            JSON.stringify({
              id: 'file-cd',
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
      fireEvent.change(input, {
        target: {
          files: [new File([new Uint8Array(100)], 'talk.pdf', { type: 'application/pdf' })],
        },
      });
      fireEvent.click(screen.getByRole('button', { name: /Tải slide lên/i }));

      const lockedBtn = await screen.findByRole('button', { name: /Xác minh lại \(2s\)/i });
      expect(lockedBtn).toBeDisabled();

      await act(async () => {
        await vi.advanceTimersByTimeAsync(2000);
      });

      const readyBtn = await screen.findByRole('button', { name: /^Xác minh lại$/i });
      expect(readyBtn).not.toBeDisabled();

      fireEvent.click(readyBtn);
      await waitFor(() => {
        expect(onChanged).toHaveBeenCalledTimes(1);
      });
    } finally {
      vi.useRealTimers();
    }
  });

  it('clears pendingFileId and hides "Xác minh lại" on 400/409 from API-27 and restarts fresh init on retry (error -> selected)', async () => {
    saveSession('speaker-jwt', 3600);

    class MockXHR {
      upload: { onprogress: ((e: ProgressEvent) => void) | null } = { onprogress: null };
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      ontimeout: (() => void) | null = null;
      onabort: (() => void) | null = null;
      status = 200;
      open = vi.fn();
      setRequestHeader = vi.fn();
      abort = vi.fn();
      send = vi.fn(() => {
        this.onload?.();
      });
    }
    vi.stubGlobal('XMLHttpRequest', MockXHR as unknown as typeof XMLHttpRequest);

    let initCalls = 0;
    const completedIds: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith('/files') && init?.method === 'POST') {
        initCalls += 1;
        return new Response(
          JSON.stringify({
            file: {
              id: `file-${initCalls}`,
              status: 'pending',
              original_filename: 'talk.pdf',
              file_kind: 'pdf',
              content_type: 'application/pdf',
              size_bytes: 100,
              completed_at: null,
            },
            upload: {
              method: 'PUT',
              url: `https://storage.example.test/bucket/file-${initCalls}`,
              headers: { 'Content-Type': 'application/pdf' },
            },
          }),
          { status: 201 },
        );
      }
      if (url.endsWith('/files/file-1/complete') && init?.method === 'POST') {
        completedIds.push('file-1');
        return new Response(
          JSON.stringify({
            error: 'validation_failed',
            description: 'Invalid signature',
            errors: { file: [{ code: 'file_signature_mismatch', message: 'Invalid PDF' }] },
          }),
          { status: 400 },
        );
      }
      if (url.endsWith('/files/file-2/complete') && init?.method === 'POST') {
        completedIds.push('file-2');
        return new Response(
          JSON.stringify({ error: 'upload_expired', description: 'Upload expired' }),
          { status: 409 },
        );
      }
      if (url.endsWith('/files/file-3/complete') && init?.method === 'POST') {
        completedIds.push('file-3');
        return new Response(
          JSON.stringify({
            id: 'file-3',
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
    fireEvent.click(screen.getByRole('button', { name: /Tải slide lên/i }));

    // 400 validation_failed clears pendingFileId: NO "Xác minh lại", shows "Thử lại" & "Chọn tệp khác".
    await waitFor(() => {
      expect(screen.getByText(/không khớp với định dạng PDF hoặc PPTX/i)).toBeInTheDocument();
    });
    expect(screen.queryByRole('button', { name: /Xác minh lại/i })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Chọn tệp khác/i })).toBeInTheDocument();

    // Clicking "Thử lại" starts a NEW init (file-2), which then fails with 409 upload_expired.
    fireEvent.click(screen.getByRole('button', { name: /^Thử lại$/i }));
    await waitFor(() => {
      expect(screen.getByText(/Phiên tải tệp lên đã hết hạn/i)).toBeInTheDocument();
    });
    expect(screen.queryByRole('button', { name: /Xác minh lại/i })).not.toBeInTheDocument();
    expect(initCalls).toBe(2);

    // Clicking "Thử lại" starts fresh init (file-3) and succeeds.
    fireEvent.click(screen.getByRole('button', { name: /^Thử lại$/i }));
    await waitFor(() => {
      expect(onChanged).toHaveBeenCalledTimes(1);
    });
    expect(initCalls).toBe(3);
    expect(completedIds).toEqual(['file-1', 'file-2', 'file-3']);
  });

  it('clears pendingFileId and hides "Xác minh lại" on XHR PUT failure, timeout, abort, and file replacement', async () => {
    saveSession('speaker-jwt', 3600);

    let xhrMode: 'fail_403' | 'timeout' | 'abort_manual' | 'ok' = 'fail_403';
    let sendCount = 0;

    class MockXHR {
      upload: { onprogress: ((e: ProgressEvent) => void) | null } = { onprogress: null };
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      ontimeout: (() => void) | null = null;
      onabort: (() => void) | null = null;
      status = 200;
      open = vi.fn();
      setRequestHeader = vi.fn();
      abort = vi.fn(() => {
        this.onabort?.();
      });
      send = vi.fn(() => {
        sendCount += 1;
        if (xhrMode === 'fail_403') {
          this.status = 403;
          this.onload?.();
        } else if (xhrMode === 'timeout') {
          this.ontimeout?.();
        } else if (xhrMode === 'ok') {
          this.status = 200;
          this.onload?.();
        }
      });
    }
    vi.stubGlobal('XMLHttpRequest', MockXHR as unknown as typeof XMLHttpRequest);

    let completeCalled = 0;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith('/files') && init?.method === 'POST') {
        return new Response(
          JSON.stringify({
            file: {
              id: 'file-put',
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
              headers: { 'Content-Type': 'application/pdf' },
            },
          }),
          { status: 201 },
        );
      }
      if (url.endsWith('/complete') && init?.method === 'POST') {
        completeCalled += 1;
        return new Response(
          JSON.stringify({ error: 'service_unavailable', description: 'Busy' }),
          { status: 503, headers: { 'Retry-After': '0' } },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <SlideUploader
        submissionId="sub-1"
        activeFile={null}
        canManageFiles={true}
        onChanged={vi.fn()}
      />,
    );

    const input = screen.getByLabelText(/Tải lên tệp slide/i);
    const pdf1 = new File([new Uint8Array(100)], 'talk1.pdf', { type: 'application/pdf' });
    fireEvent.change(input, { target: { files: [pdf1] } });
    fireEvent.click(screen.getByRole('button', { name: /Tải slide lên/i }));

    // 1. PUT 403 -> no "Xác minh lại", complete NOT called.
    await waitFor(() => {
      expect(screen.getByText(/HTTP 403/i)).toBeInTheDocument();
    });
    expect(screen.queryByRole('button', { name: /Xác minh lại/i })).not.toBeInTheDocument();
    expect(completeCalled).toBe(0);

    // 2. PUT timeout -> no "Xác minh lại", complete NOT called.
    xhrMode = 'timeout';
    fireEvent.click(screen.getByRole('button', { name: /^Thử lại$/i }));
    await waitFor(() => {
      expect(screen.getByText(/Quá thời gian tải tệp/i)).toBeInTheDocument();
    });
    expect(screen.queryByRole('button', { name: /Xác minh lại/i })).not.toBeInTheDocument();
    expect(completeCalled).toBe(0);

    // 3. Manual abort -> returns to selected state, no "Xác minh lại".
    xhrMode = 'abort_manual';
    fireEvent.click(screen.getByRole('button', { name: /^Thử lại$/i }));
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /Hủy tải lên/i })).toBeInTheDocument();
    });
    expect(sendCount).toBe(3);
    fireEvent.click(screen.getByRole('button', { name: /Hủy tải lên/i }));
    await waitFor(() => {
      expect(screen.getByText(/Bạn đã hủy quá trình tải tệp lên/i)).toBeInTheDocument();
    });
    expect(screen.queryByRole('button', { name: /Xác minh lại/i })).not.toBeInTheDocument();

    // 4. After 503 on complete, replacing or removing selected file clears "Xác minh lại".
    xhrMode = 'ok';
    fireEvent.click(screen.getByRole('button', { name: /Tải slide lên/i }));
    await screen.findByRole('button', { name: /^Xác minh lại$/i });

    const pdf2 = new File([new Uint8Array(120)], 'talk2.pdf', { type: 'application/pdf' });
    fireEvent.change(input, { target: { files: [pdf2] } });
    expect(screen.queryByRole('button', { name: /Xác minh lại/i })).not.toBeInTheDocument();
    expect(screen.getByText('talk2.pdf')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Bỏ chọn/i }));
    expect(screen.queryByText('talk2.pdf')).not.toBeInTheDocument();
  });

  it('displays last_admin_protected error on AdminUsersPage role demotion 409 without mutating role', async () => {
    saveSession('admin-jwt', 3600);

    const apiErr = new ApiError({
      status: 409,
      code: 'last_admin_protected',
      description: 'Cannot demote last active admin',
    });
    expect(getFriendlyErrorMessage(apiErr)).toBe(
      'Không thể hạ vai trò của Admin hoạt động cuối cùng.',
    );

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'admin-1',
            email: 'admin1@example.com',
            name: 'Admin One',
            role: 'admin',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/users?')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'admin-1',
                email: 'admin1@example.com',
                name: 'Admin One',
                role: 'admin',
                status: 'active',
                email_verified: true,
                created_at: '2026-01-01T00:00:00Z',
              },
              {
                id: 'admin-2',
                email: 'admin2@example.com',
                name: 'Admin Two',
                role: 'admin',
                status: 'active',
                email_verified: true,
                created_at: '2026-01-02T00:00:00Z',
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 2 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/users/admin-2/role' && init?.method === 'PATCH') {
        return new Response(
          JSON.stringify({
            error: 'last_admin_protected',
            description: 'Cannot demote last active admin.',
          }),
          { status: 409 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/users']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/users" element={<AdminUsersPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    const adminTwoSelect = (await screen.findByLabelText(
      'Vai trò của Admin Two',
    )) as HTMLSelectElement;
    expect(adminTwoSelect.value).toBe('admin');

    fireEvent.change(adminTwoSelect, { target: { value: 'user' } });

    await waitFor(() => {
      expect(
        screen.getByText('Không thể hạ vai trò của Admin hoạt động cuối cùng.'),
      ).toBeInTheDocument();
    });
    expect(adminTwoSelect.value).toBe('admin');
  });

  it('hides Approve/Reject on AdminSubmissionDetailPage for pending submission on completed/cancelled event while keeping slide download', async () => {
    saveSession('admin-jwt', 3600);
    const openSpy = vi.spyOn(window, 'open').mockImplementation(() => null);
    let eventStatus: 'completed' | 'cancelled' = 'completed';

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'admin-1',
            email: 'admin@example.com',
            name: 'Admin Reviewer',
            role: 'admin',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/speaker-submissions/sub-ended') {
        return new Response(
          JSON.stringify({
            id: 'sub-ended',
            event: {
              id: 'ev-ended',
              title: 'Past Summit',
              status: eventStatus,
              starts_at: '2026-10-01T02:00:00Z',
            },
            applicant: {
              id: 'user-2',
              name: 'Speaker Two',
              email: 'speaker2@example.com',
            },
            topic_title: 'Ended Event Talk',
            topic_description: 'Details',
            speaker_bio: 'Bio',
            tags: ['rust'],
            estimated_duration_minutes: 30,
            notes_to_admin: null,
            status: 'pending',
            effective_status: `event_${eventStatus}`,
            reviewed_by: null,
            reviewed_at: null,
            review_note: null,
            file: {
              id: 'file-ended',
              status: 'active',
              original_filename: 'deck.pdf',
              file_kind: 'pdf',
              content_type: 'application/pdf',
              size_bytes: 2048,
              completed_at: '2026-09-25T10:00:00Z',
            },
            submitted_at: '2026-09-20T09:00:00Z',
            updated_at: '2026-09-25T10:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/speaker-submissions/sub-ended/files/file-ended/download-url') {
        return new Response(
          JSON.stringify({
            url: 'https://storage.example.test/deck.pdf?sig=ok',
            expires_at: '2026-11-15T13:00:00Z',
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const firstRender = render(
      <MemoryRouter initialEntries={['/admin/submissions/sub-ended']}>
        <AuthProvider>
          <Routes>
            <Route
              path="/admin/submissions/:submissionId"
              element={<AdminSubmissionDetailPage />}
            />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByText('Ended Event Talk')).toBeInTheDocument();
    });
    expect(screen.getAllByText('Sự kiện đã kết thúc').length).toBeGreaterThan(0);
    expect(screen.getByText(/Sự kiện đã kết thúc — Không thể xét duyệt/i)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Phê duyệt/i })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Từ chối/i })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Tải slide xuống/i }));
    await waitFor(() => {
      expect(openSpy).toHaveBeenCalledWith(
        'https://storage.example.test/deck.pdf?sig=ok',
        '_blank',
        'noopener,noreferrer',
      );
    });

    firstRender.unmount();
    eventStatus = 'cancelled';

    render(
      <MemoryRouter initialEntries={['/admin/submissions/sub-ended']}>
        <AuthProvider>
          <Routes>
            <Route
              path="/admin/submissions/:submissionId"
              element={<AdminSubmissionDetailPage />}
            />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByText(/Sự kiện đã bị hủy — Không thể xét duyệt/i)).toBeInTheDocument();
    });
    expect(screen.getAllByText('Sự kiện đã hủy').length).toBeGreaterThan(0);
    expect(screen.queryByRole('button', { name: /Phê duyệt/i })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Từ chối/i })).not.toBeInTheDocument();
  });

  it('disables edit/withdraw/upload on MySubmissionDetailPage for pending submission on completed/cancelled event while preserving download until retention purge', async () => {
    saveSession('speaker-jwt', 3600);
    const openSpy = vi.spyOn(window, 'open').mockImplementation(() => null);
    let hasFile = true;
    let eventStatus: 'completed' | 'cancelled' = 'completed';

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'user-1',
            email: 'speaker@example.com',
            name: 'Speaker One',
            role: 'user',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/speaker-submissions/sub-ended') {
        return new Response(
          JSON.stringify({
            id: 'sub-ended',
            participation_id: 'part-sub-ended',
            event: {
              id: 'ev-ended',
              title: 'Completed Conf',
              status: eventStatus,
              starts_at: '2026-10-01T02:00:00Z',
            },
            topic_title: 'Pending Talk On Completed Event',
            topic_description: 'Talk summary',
            speaker_bio: 'Speaker bio',
            tags: ['rust'],
            estimated_duration_minutes: 30,
            notes_to_admin: null,
            status: 'pending',
            effective_status: `event_${eventStatus}`,
            review_note: null,
            can_edit: false,
            can_manage_files: false,
            file: hasFile
              ? {
                  id: 'file-ret',
                  status: 'active',
                  original_filename: 'retained.pdf',
                  file_kind: 'pdf',
                  content_type: 'application/pdf',
                  size_bytes: 1024,
                  completed_at: '2026-09-25T10:00:00Z',
                }
              : null,
            submitted_at: '2026-09-20T09:00:00Z',
            reviewed_at: null,
            updated_at: '2026-09-25T10:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-ended') {
        return new Response(
          JSON.stringify({
            id: 'ev-ended',
            title: 'Completed Conf',
            description: 'Desc',
            status: eventStatus,
            starts_at: '2026-10-01T02:00:00Z',
            ends_at: '2026-10-01T09:00:00Z',
            timezone: 'Asia/Ho_Chi_Minh',
            location: { type: 'online', venue_name: null, venue_address: null, online_url: null },
            capacity: 100,
            registered_count: 10,
            seats_remaining: 90,
            registration_closes_at: null,
            cancellation_deadline: null,
            speaker_application_window: { enabled: true, closes_at: null, is_open: false },
            speaker_materials_closes_at: null,
            max_speakers: 5,
            approved_speaker_count: 0,
            published_at: '2026-09-01T00:00:00Z',
            cancelled_at: null,
            cancellation_reason: null,
            created_at: '2026-09-01T00:00:00Z',
            updated_at: '2026-10-01T10:00:00Z',
            viewer: null,
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/speaker-submissions/sub-ended/files/file-ret/download-url') {
        return new Response(
          JSON.stringify({ url: 'https://storage.example.test/retained.pdf?sig=1' }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const view1 = render(
      <MemoryRouter initialEntries={['/me/submissions/sub-ended']}>
        <AuthProvider>
          <Routes>
            <Route path="/me/submissions/:submissionId" element={<MySubmissionDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByText('Pending Talk On Completed Event')).toBeInTheDocument();
    });
    expect(screen.getByText('Sự kiện đã kết thúc')).toBeInTheDocument();
    expect(
      screen.getByText(/Sự kiện đã kết thúc — Đề xuất không được xét duyệt/i),
    ).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Chỉnh sửa đề xuất/i })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Rút đề xuất/i })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Xóa slide/i })).not.toBeInTheDocument();
    expect(screen.queryByLabelText(/Tải lên tệp slide/i)).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Tải xuống/i }));
    await waitFor(() => {
      expect(openSpy).toHaveBeenCalledWith(
        'https://storage.example.test/retained.pdf?sig=1',
        '_blank',
        'noopener,noreferrer',
      );
    });

    view1.unmount();

    // After retention deletes the file (file: null) on completed event:
    hasFile = false;
    const view2 = render(
      <MemoryRouter initialEntries={['/me/submissions/sub-ended']}>
        <AuthProvider>
          <Routes>
            <Route path="/me/submissions/:submissionId" element={<MySubmissionDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByText(/Không có tệp slide khả dụng/i)).toBeInTheDocument();
    });
    expect(screen.queryByRole('button', { name: /Tải xuống/i })).not.toBeInTheDocument();
    view2.unmount();

    // Cancelled event:
    eventStatus = 'cancelled';
    render(
      <MemoryRouter initialEntries={['/me/submissions/sub-ended']}>
        <AuthProvider>
          <Routes>
            <Route path="/me/submissions/:submissionId" element={<MySubmissionDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByText('Sự kiện đã hủy')).toBeInTheDocument();
    });
    expect(screen.queryByRole('button', { name: /Chỉnh sửa đề xuất/i })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Rút đề xuất/i })).not.toBeInTheDocument();
  });

  it('passes server-side time filter & resets page to 1 on MyParticipationsPage without client-side filtering (V46)', async () => {
    saveSession('speaker-jwt', 3600);
    const requestedUrls: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'user-1',
            email: 'speaker@example.com',
            name: 'Speaker One',
            role: 'user',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/me/registrations')) {
        return new Response(
          JSON.stringify({
            data: [],
            meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 },
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/me/speaker-submissions')) {
        requestedUrls.push(url);
        const parsed = new URL(url, 'http://localhost');
        const time = parsed.searchParams.get('time');
        const page = Number(parsed.searchParams.get('page') || '1');

        if (time === 'upcoming') {
          return new Response(
            JSON.stringify({
              data: [
                {
                  id: 'sub-up-1',
                  participation_id: 'part-sub-up-1',
                  event: {
                    id: 'ev-up',
                    title: 'Server Upcoming Event',
                    status: 'published',
                    // Deliberately past timestamp to prove UI trusts server result without client-side filtering.
                    starts_at: '2020-01-01T00:00:00Z',
                  },
                  topic_title: 'Server Filtered Upcoming Talk',
                  topic_description: null,
                  speaker_bio: null,
                  tags: [],
                  estimated_duration_minutes: 30,
                  notes_to_admin: null,
                  status: 'pending',
                  effective_status: 'pending',
                  review_note: null,
                  can_edit: true,
                  can_manage_files: true,
                  file: null,
                  submitted_at: '2026-11-01T00:00:00Z',
                  reviewed_at: null,
                  updated_at: '2026-11-01T00:00:00Z',
                },
              ],
              meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
            }),
            { status: 200 },
          );
        }

        if (time === 'past') {
          return new Response(
            JSON.stringify({
              data: [],
              meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 },
            }),
            { status: 200 },
          );
        }

        return new Response(
          JSON.stringify({
            data: [
              {
                id: `sub-page-${page}`,
                participation_id: `part-sub-page-${page}`,
                event: {
                  id: 'ev-1',
                  title: 'Completed Conf',
                  status: 'completed',
                  starts_at: '2026-10-01T00:00:00Z',
                },
                topic_title: `Submission Page ${page}`,
                topic_description: null,
                speaker_bio: null,
                tags: [],
                estimated_duration_minutes: 30,
                notes_to_admin: null,
                status: 'pending',
                effective_status: 'event_completed',
                review_note: null,
                can_edit: false,
                can_manage_files: false,
                file: null,
                submitted_at: '2026-09-01T00:00:00Z',
                reviewed_at: null,
                updated_at: '2026-09-01T00:00:00Z',
              },
            ],
            meta: { page, page_size: 20, total_pages: 2, total_items: 25 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/me/participations?tab=submissions']}>
        <AuthProvider>
          <Routes>
            <Route path="/me/participations" element={<MyParticipationsPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByText('Submission Page 1')).toBeInTheDocument();
    });
    expect(screen.getByText('Sự kiện đã kết thúc')).toBeInTheDocument();
    expect(
      within(screen.getByRole('navigation', { name: 'Nội dung tham gia' })).getByRole('link', {
        name: /Bài nộp\s*\(25\)/,
      }),
    ).toHaveAttribute('aria-current', 'page');
    expect(screen.getByText(/Trang 1 \/ 2 · Tổng 25 mục/)).toBeInTheDocument();

    // Navigate to page 2.
    fireEvent.click(screen.getByRole('button', { name: /Sau/i }));
    await waitFor(() => {
      expect(screen.getByText('Submission Page 2')).toBeInTheDocument();
    });
    expect(requestedUrls.some((u) => u.includes('page=2') && u.includes('time=all'))).toBe(true);

    // Switch time filter to upcoming -> must reset page=1 and send time=upcoming.
    fireEvent.change(screen.getByLabelText('Lọc thời gian sự kiện'), {
      target: { value: 'upcoming' },
    });
    await waitFor(() => {
      expect(screen.getByText('Server Filtered Upcoming Talk')).toBeInTheDocument();
    });
    expect(
      requestedUrls.some((u) => u.includes('time=upcoming') && u.includes('page=1')),
    ).toBe(true);
    expect(
      within(screen.getByRole('navigation', { name: 'Nội dung tham gia' })).getByRole('link', {
        name: /Bài nộp\s*\(1\)/,
      }),
    ).toHaveAttribute('aria-current', 'page');

    // Switch time filter to past -> empty filtered state rendered cleanly.
    fireEvent.change(screen.getByLabelText('Lọc thời gian sự kiện'), {
      target: { value: 'past' },
    });
    await waitFor(() => {
      expect(
        screen.getByText('Không có đề xuất diễn giả phù hợp bộ lọc'),
      ).toBeInTheDocument();
    });
    expect(requestedUrls.some((u) => u.includes('time=past') && u.includes('page=1'))).toBe(true);
    expect(
      within(screen.getByRole('navigation', { name: 'Nội dung tham gia' })).getByRole('link', {
        name: /Bài nộp\s*\(0\)/,
      }),
    ).toHaveAttribute('aria-current', 'page');
  });

  it('renders effective_status badges and tones on AdminReviewQueuePage for completed/cancelled events (V39)', async () => {
    saveSession('admin-jwt', 3600);

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.startsWith('/api/v1/admin/speaker-submissions')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'sub-completed',
                event: {
                  id: 'ev-completed',
                  title: 'Ended Conf 2026',
                  status: 'completed',
                  starts_at: '2026-10-01T00:00:00Z',
                },
                applicant: { id: 'u1', name: 'Alice', email: 'alice@example.com' },
                topic_title: 'Ended Event Pending Talk',
                tags: [],
                status: 'pending',
                effective_status: 'event_completed',
                has_file: false,
                submitted_at: '2026-09-15T10:00:00Z',
                reviewed_at: null,
              },
              {
                id: 'sub-cancelled',
                event: {
                  id: 'ev-cancelled',
                  title: 'Cancelled Meetup',
                  status: 'cancelled',
                  starts_at: '2026-12-01T00:00:00Z',
                },
                applicant: { id: 'u2', name: 'Bob', email: 'bob@example.com' },
                topic_title: 'Cancelled Event Pending Talk',
                tags: [],
                status: 'pending',
                has_file: true,
                submitted_at: '2026-09-16T10:00:00Z',
                reviewed_at: null,
              },
              {
                id: 'sub-published',
                event: {
                  id: 'ev-published',
                  title: 'Open Conf 2026',
                  status: 'published',
                  starts_at: '2026-12-15T00:00:00Z',
                },
                applicant: { id: 'u3', name: 'Carol', email: 'carol@example.com' },
                topic_title: 'Open Event Pending Talk',
                tags: [],
                status: 'pending',
                effective_status: 'pending',
                has_file: false,
                submitted_at: '2026-09-17T10:00:00Z',
                reviewed_at: null,
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 3 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/submissions?status=all']}>
        <Routes>
          <Route path="/admin/submissions" element={<AdminReviewQueuePage />} />
        </Routes>
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByText('Ended Event Pending Talk')).toBeInTheDocument();
    });

    const completedBadge = screen.getByText('Sự kiện đã kết thúc', { selector: 'span.badge' });
    expect(completedBadge).toHaveClass('badge', 'badge-outline');

    const cancelledBadge = screen.getByText('Sự kiện đã hủy', { selector: 'span.badge' });
    expect(cancelledBadge).toHaveClass('badge', 'badge-destructive');

    const pendingBadge = screen.getByText('Chờ duyệt', { selector: 'span.badge' });
    expect(pendingBadge).toHaveClass('badge', 'badge-neutral');

    expect(screen.getAllByRole('link', { name: 'Xem chi tiết' })).toHaveLength(2);
    expect(screen.getAllByRole('link', { name: 'Xem & Xét duyệt' })).toHaveLength(1);
  });

  it('renders effective_status badges and tones on AdminEventDetailPage submissions tab for completed/cancelled events (V39)', async () => {
    saveSession('admin-jwt', 3600);

    let eventStatus: 'completed' | 'cancelled' = 'completed';

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/events/ev-admin-1') {
        return new Response(
          JSON.stringify({
            id: 'ev-admin-1',
            title: 'Admin Audited Event',
            description: 'Description',
            location: {
              type: 'in_person',
              venue_name: 'Hall A',
              venue_address: '1 Main St',
              online_url: null,
            },
            starts_at: '2026-10-01T09:00:00Z',
            ends_at: '2026-10-01T17:00:00Z',
            timezone: 'Asia/Ho_Chi_Minh',
            status: eventStatus,
            capacity: 100,
            registered_count: 10,
            seats_remaining: 90,
            registration_closes_at: null,
            cancellation_deadline: null,
            speaker_application_window: {
              enabled: true,
              closes_at: null,
              is_open: false,
            },
            speaker_materials_closes_at: null,
            max_speakers: 5,
            approved_speaker_count: 1,
            published_at: '2026-08-01T00:00:00Z',
            cancelled_at: eventStatus === 'cancelled' ? '2026-09-20T00:00:00Z' : null,
            cancellation_reason: eventStatus === 'cancelled' ? 'Weather' : null,
            created_at: '2026-07-01T00:00:00Z',
            updated_at: '2026-09-20T00:00:00Z',
            viewer: null,
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-admin-1/notification-summary')) {
        return new Response(
          JSON.stringify({
            event_id: 'ev-admin-1',
            outbox_status: 'sent',
            total: 10,
            queued: 0,
            sending: 0,
            sent: 10,
            failed: 0,
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-admin-1/registrations')) {
        return new Response(
          JSON.stringify({
            data: [],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 0 },
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/speaker-submissions')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'sub-ev-pending',
                event: {
                  id: 'ev-admin-1',
                  title: 'Admin Audited Event',
                  status: eventStatus,
                  starts_at: '2026-10-01T09:00:00Z',
                },
                applicant: { id: 'u1', name: 'Speaker Pending', email: 'sp@example.com' },
                topic_title: 'Event Tab Pending Talk',
                tags: [],
                status: 'pending',
                effective_status: eventStatus === 'completed' ? 'event_completed' : undefined,
                has_file: false,
                submitted_at: '2026-09-01T00:00:00Z',
                reviewed_at: null,
              },
              {
                id: 'sub-ev-rejected',
                event: {
                  id: 'ev-admin-1',
                  title: 'Admin Audited Event',
                  status: eventStatus,
                  starts_at: '2026-10-01T09:00:00Z',
                },
                applicant: { id: 'u2', name: 'Speaker Rejected', email: 'sr@example.com' },
                topic_title: 'Event Tab Rejected Talk',
                tags: [],
                status: 'rejected',
                effective_status: 'rejected',
                has_file: false,
                submitted_at: '2026-09-02T00:00:00Z',
                reviewed_at: '2026-09-05T00:00:00Z',
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 2 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const completedView = render(
      <MemoryRouter initialEntries={['/admin/events/ev-admin-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    const subsTab = await screen.findByRole('tab', { name: /Đề xuất diễn giả \(2\)/i });
    fireEvent.click(subsTab);

    await waitFor(() => {
      expect(screen.getByText('Event Tab Pending Talk')).toBeInTheDocument();
    });
    expect(screen.getByText('Sự kiện đã kết thúc')).toHaveClass('badge', 'badge-outline');
    expect(screen.getByText('Bị từ chối')).toHaveClass('badge', 'badge-destructive');
    expect(screen.queryByText('Chờ duyệt')).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Xem & Duyệt' })).not.toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: 'Xem chi tiết' })).toHaveLength(2);

    completedView.unmount();

    // Cancelled event variant (even when effective_status is omitted from payload)
    eventStatus = 'cancelled';
    render(
      <MemoryRouter initialEntries={['/admin/events/ev-admin-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    const cancelledSubsTab = await screen.findByRole('tab', { name: /Đề xuất diễn giả \(2\)/i });
    fireEvent.click(cancelledSubsTab);

    await waitFor(() => {
      expect(screen.getByText('Event Tab Pending Talk')).toBeInTheDocument();
    });
    expect(screen.getByText('Sự kiện đã hủy')).toHaveClass('badge', 'badge-destructive');
    expect(screen.queryByText('Chờ duyệt')).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Xem & Duyệt' })).not.toBeInTheDocument();
  });
});

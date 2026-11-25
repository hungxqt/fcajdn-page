import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../../context/AuthContext';
import { clearCsrfToken } from '../../../lib/csrf';
import { LoginPage } from '../LoginPage';
import { RegisterPage } from '../RegisterPage';
import { ForgotPasswordPage } from '../ForgotPasswordPage';
import { ResetPasswordPage } from '../ResetPasswordPage';
import { VerifyEmailPage } from '../VerifyEmailPage';

function makeAuthWrapper(initialEntry: string) {
  return render(
    <MemoryRouter initialEntries={[initialEntry]}>
      <AuthProvider>
        <Routes>
          <Route path="/login" element={<LoginPage />} />
          <Route path="/register" element={<RegisterPage />} />
          <Route path="/forgot-password" element={<ForgotPasswordPage />} />
          <Route path="/reset-password" element={<ResetPasswordPage />} />
          <Route path="/verify-email" element={<VerifyEmailPage />} />
          <Route path="/events" element={<div data-testid="events-home">Events</div>} />
        </Routes>
      </AuthProvider>
    </MemoryRouter>,
  );
}

describe('Auth page resilience: single-flight submit guards, IME safety, 429 cooldown & recovery UI', () => {
  beforeEach(() => {
    clearCsrfToken();
    localStorage.clear();
    sessionStorage.clear();
  });

  afterEach(() => {
    vi.useRealTimers();
    cleanup();
    vi.restoreAllMocks();
    clearCsrfToken();
  });

  it('LoginPage initializes with 1 /bootstrap request and blocks rapid double-click and double-Enter submissions', async () => {
    let resolveLogin!: (res: Response) => void;
    const calls: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      calls.push(url);
      if (url === '/api/v1/auth/bootstrap') {
        return new Response(
          JSON.stringify({ authenticated: false, user: null, csrf_token: 'p.boot-token' }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/auth/login') {
        return new Promise<Response>((resolve) => {
          resolveLogin = resolve;
        });
      }
      return new Response('{}', { status: 404 });
    });

    makeAuthWrapper('/login');
    await waitFor(() => {
      expect(calls).toEqual(['/api/v1/auth/bootstrap']);
    });

    fireEvent.change(screen.getByLabelText(/^Email/i), { target: { value: 'user@example.com' } });
    fireEvent.change(screen.getByLabelText(/^Password/i), { target: { value: 'StrongPass123!' } });

    const submitBtn = screen.getByRole('button', { name: 'Sign in' });
    const form = submitBtn.closest('form')!;

    // Trigger rapid click + simultaneous form submit before React re-renders.
    fireEvent.click(submitBtn);
    fireEvent.submit(form);
    fireEvent.click(submitBtn);

    await waitFor(() => {
      expect(resolveLogin).toBeTypeOf('function');
    });
    expect(submitBtn).toBeDisabled();
    expect(calls.filter((u) => u === '/api/v1/auth/login')).toHaveLength(1);
    expect(calls).toEqual(['/api/v1/auth/bootstrap', '/api/v1/auth/login']);

    await act(async () => {
      resolveLogin(
        new Response(
          JSON.stringify({ error: 'invalid_credentials', description: 'Wrong password' }),
          { status: 401 },
        ),
      );
    });

    await waitFor(() => {
      expect(submitBtn).not.toBeDisabled();
    });
    expect(screen.getByRole('alert')).toHaveTextContent(/Email or password is incorrect/i);
  });

  it('LoginPage blocks Enter submission during IME composition', async () => {
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(
        JSON.stringify({ authenticated: false, user: null, csrf_token: 'p.boot' }),
        { status: 200 },
      ),
    );

    makeAuthWrapper('/login');
    await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(1));

    const emailInput = screen.getByLabelText(/^Email/i);
    const form = emailInput.closest('form')!;
    const keyDownEvt = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
    Object.defineProperty(keyDownEvt, 'keyCode', { value: 229 });
    Object.defineProperty(keyDownEvt, 'isComposing', { value: true });

    act(() => {
      form.dispatchEvent(keyDownEvt);
    });
    expect(keyDownEvt.defaultPrevented).toBe(true);
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it('LoginPage enforces HTTP 429 cooldown timer, keeps credentials intact, and does not auto-resubmit', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let loginCalls = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/auth/bootstrap') {
        return new Response(
          JSON.stringify({ authenticated: false, user: null, csrf_token: 'p.boot' }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/auth/login') {
        loginCalls += 1;
        return new Response(
          JSON.stringify({
            error: 'rate_limited',
            description: 'Too many requests',
            errors: { retry_after_seconds: 3 },
          }),
          { status: 429, headers: { 'Retry-After': '3' } },
        );
      }
      return new Response('{}', { status: 404 });
    });

    makeAuthWrapper('/login');
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10);
    });

    const emailEl = screen.getByLabelText(/^Email/i) as HTMLInputElement;
    const passEl = screen.getByLabelText(/^Password/i) as HTMLInputElement;
    fireEvent.change(emailEl, { target: { value: 'nat-user@example.com' } });
    fireEvent.change(passEl, { target: { value: 'KeepMyPassword1!' } });
    fireEvent.submit(emailEl.closest('form')!);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(10);
    });

    expect(loginCalls).toBe(1);
    expect(screen.getByRole('button', { name: /Wait 3s/i })).toBeDisabled();
    expect(emailEl.value).toBe('nat-user@example.com');
    expect(passEl.value).toBe('KeepMyPassword1!');

    await act(async () => {
      await vi.advanceTimersByTimeAsync(3500);
    });

    expect(screen.getByRole('button', { name: 'Sign in' })).not.toBeDisabled();
    expect(loginCalls).toBe(1);
  });

  it('LoginPage shows Check sign-in status recovery action on uncertain outcome and navigates once recovered', async () => {
    let phase: 'initial' | 'dropped' | 'recovered' = 'initial';
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/auth/bootstrap') {
        if (phase === 'recovered') {
          return new Response(
            JSON.stringify({
              authenticated: true,
              user: {
                id: 'u-1',
                email: 'user@example.com',
                name: 'Recovered',
                role: 'user',
                status: 'active',
                email_verified: true,
                created_at: '2026-11-01T00:00:00Z',
                email_ownership: { status: 'proven', verified_at: '2026-11-01T00:00:00Z' },
                verification: { status: 'verified', method: 'email_link', verified_at: '2026-11-01T00:00:00Z' },
                pending_email_change: null,
                avatar_version: '0',
                avatar: null,
                mfa_enabled: false,
                mfa_enabled_at: null,
                headline: null,
                default_speaker_bio: null,
                github_url: null,
                linkedin_url: null,
                website_url: null,
                profile: {
                  occupation_status: null,
                  school_name: null,
                  cloud_experience_band: null,
                  job_title: null,
                  company_name: null,
                  linkedin_url: null,
                  facebook_url: null,
                  complete: true,
                  missing_fields: [],
                },
              },
              csrf_token: 'a.recovered',
            }),
            { status: 200 },
          );
        }
        return new Response(
          JSON.stringify({ authenticated: false, user: null, csrf_token: 'p.boot' }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/auth/login') {
        phase = 'dropped';
        throw new TypeError('connection dropped');
      }
      return new Response('{}', { status: 404 });
    });

    makeAuthWrapper('/login');
    await waitFor(() => expect(screen.getByRole('button', { name: 'Sign in' })).toBeInTheDocument());

    fireEvent.change(screen.getByLabelText(/^Email/i), { target: { value: 'user@example.com' } });
    fireEvent.change(screen.getByLabelText(/^Password/i), { target: { value: 'StrongPass123!' } });
    fireEvent.submit(screen.getByRole('button', { name: 'Sign in' }).closest('form')!);

    const checkBtn = await screen.findByRole('button', { name: /Check sign-in status/i });
    phase = 'recovered';
    fireEvent.click(checkBtn);

    expect(await screen.findByTestId('events-home')).toBeInTheDocument();
  });

  it('RegisterPage, ForgotPasswordPage, ResetPasswordPage, and VerifyEmailPage enforce synchronous double-submit guards', async () => {
    const postCounts: Record<string, number> = {};
    let pendingResolver: ((r: Response) => void) | null = null;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/auth/bootstrap') {
        return new Response(
          JSON.stringify({ authenticated: false, user: null, csrf_token: 'p.boot' }),
          { status: 200 },
        );
      }
      if ((init?.method ?? 'GET') === 'POST') {
        postCounts[url] = (postCounts[url] ?? 0) + 1;
        return new Promise<Response>((resolve) => {
          pendingResolver = resolve;
        });
      }
      return new Response('{}', { status: 404 });
    });

    // 1. RegisterPage
    makeAuthWrapper('/register');
    await waitFor(() => expect(screen.getByRole('button', { name: 'Register' })).toBeInTheDocument());
    fireEvent.change(screen.getByLabelText(/Full name/i), { target: { value: 'Nguyen An' } });
    fireEvent.change(screen.getByLabelText(/^Email/i), { target: { value: 'an@example.com' } });
    fireEvent.change(screen.getByLabelText(/^Password/i), { target: { value: 'StrongPass123!' } });
    const regBtn = screen.getByRole('button', { name: 'Register' });
    fireEvent.click(regBtn);
    fireEvent.submit(regBtn.closest('form')!);
    await waitFor(() => expect(pendingResolver).not.toBeNull());
    expect(regBtn).toBeDisabled();
    expect(postCounts['/api/v1/auth/register']).toBe(1);
    await act(async () => {
      pendingResolver?.(new Response(JSON.stringify({ message: 'Sent' }), { status: 202 }));
    });
    expect(await screen.findByText(/Check your inbox/i)).toBeInTheDocument();
    cleanup();
    pendingResolver = null;

    // 2. ForgotPasswordPage
    makeAuthWrapper('/forgot-password');
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /Send password reset/i })).toBeInTheDocument(),
    );
    fireEvent.change(screen.getByLabelText(/^Email/i), { target: { value: 'an@example.com' } });
    const forgotBtn = screen.getByRole('button', { name: /Send password reset/i });
    fireEvent.click(forgotBtn);
    fireEvent.submit(forgotBtn.closest('form')!);
    await waitFor(() => expect(pendingResolver).not.toBeNull());
    expect(forgotBtn).toBeDisabled();
    expect(postCounts['/api/v1/auth/forgot-password']).toBe(1);
    await act(async () => {
      pendingResolver?.(new Response(JSON.stringify({ message: 'Sent' }), { status: 200 }));
    });
    expect(await screen.findByText(/password reset link has been sent/i)).toBeInTheDocument();
    cleanup();
    pendingResolver = null;

    // 3. ResetPasswordPage
    makeAuthWrapper('/reset-password?token=tok-123');
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /Update password/i })).toBeInTheDocument(),
    );
    fireEvent.change(screen.getByLabelText(/^New password/i), { target: { value: 'NewStrongPass123!' } });
    fireEvent.change(screen.getByLabelText(/Confirm new password/i), {
      target: { value: 'NewStrongPass123!' },
    });
    const resetBtn = screen.getByRole('button', { name: /Update password/i });
    fireEvent.click(resetBtn);
    fireEvent.submit(resetBtn.closest('form')!);
    await waitFor(() => expect(pendingResolver).not.toBeNull());
    expect(resetBtn).toBeDisabled();
    expect(postCounts['/api/v1/auth/reset-password']).toBe(1);
    await act(async () => {
      pendingResolver?.(new Response(JSON.stringify({ message: 'Updated' }), { status: 200 }));
    });
    expect(await screen.findByText(/password has been updated/i)).toBeInTheDocument();
    cleanup();
    pendingResolver = null;

    // 4. VerifyEmailPage resend form
    makeAuthWrapper('/verify-email');
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /Resend verification/i })).toBeInTheDocument(),
    );
    fireEvent.change(screen.getByLabelText(/^Email/i), { target: { value: 'an@example.com' } });
    const resendBtn = screen.getByRole('button', { name: /Resend verification/i });
    fireEvent.click(resendBtn);
    fireEvent.submit(resendBtn.closest('form')!);
    await waitFor(() => expect(pendingResolver).not.toBeNull());
    expect(resendBtn).toBeDisabled();
    expect(postCounts['/api/v1/auth/resend-verification']).toBe(1);
    await act(async () => {
      pendingResolver?.(new Response(JSON.stringify({ message: 'Sent' }), { status: 200 }));
    });
    expect(await screen.findByText(/new link has been sent/i)).toBeInTheDocument();
  });
});

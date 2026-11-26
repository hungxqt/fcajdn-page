import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { AuthProvider } from '../../../context/AuthContext';
import { clearCsrfToken } from '../../../lib/csrf';
import { LoginPage } from '../LoginPage';
import { RegisterPage } from '../RegisterPage';
import { ResetPasswordPage } from '../ResetPasswordPage';
import { VerifyEmailPage } from '../VerifyEmailPage';
import { UnsubscribePage } from '../../public/UnsubscribePage';
import * as oauthRedirect from '../../../lib/oauthRedirect';

function Echo() {
  const loc = useLocation();
  return <div data-testid="echo">{`${loc.pathname}${loc.search}`}</div>;
}

function renderAt(entry: string) {
  return render(
    <MemoryRouter initialEntries={[entry]}>
      <AuthProvider>
        <Routes>
          <Route path="/login" element={<LoginPage />} />
          <Route path="/register" element={<RegisterPage />} />
          <Route path="/verify-email" element={<VerifyEmailPage />} />
          <Route path="/reset-password" element={<ResetPasswordPage />} />
          <Route path="/unsubscribe" element={<UnsubscribePage />} />
          <Route path="/events/:id" element={<Echo />} />
          <Route path="/events" element={<Echo />} />
        </Routes>
      </AuthProvider>
    </MemoryRouter>,
  );
}

function mockFetch(handler?: (url: string, method: string) => Response | undefined) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = typeof input === 'string' ? input : input.toString();
    const method = init?.method ?? 'GET';
    const custom = handler?.(url, method);
    if (custom) return custom;
    if (url === '/api/v1/auth/bootstrap') {
      return new Response(JSON.stringify({ authenticated: false, user: null, csrf_token: 'p.boot' }), { status: 200 });
    }
    if (url === '/api/v1/auth/csrf') return new Response(JSON.stringify({ csrf_token: 'p.csrf' }), { status: 200 });
    return new Response('{}', { status: 200, headers: { 'Content-Type': 'application/json' } });
  });
}

beforeEach(() => {
  clearCsrfToken();
  localStorage.clear();
  sessionStorage.clear();
  window.history.replaceState(null, '', '/');
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  clearCsrfToken();
});

describe('3.1 · 2: next survives Login, Register and Verify email', () => {
  it('Login keeps next on the Register link and ignores an external next', async () => {
    mockFetch();
    const view = renderAt('/login?next=%2Fevents%2Fev-1');
    expect(await screen.findByRole('link', { name: /Need an account/ })).toHaveAttribute('href', '/register?next=%2Fevents%2Fev-1');
    view.unmount();
    renderAt('/login?next=https%3A%2F%2Fevil.test');
    expect(await screen.findByRole('link', { name: /Need an account/ })).toHaveAttribute('href', '/register');
  });

  it('Register keeps next on its links and remembers it for the verification e-mail', async () => {
    mockFetch();
    renderAt('/register?next=%2Fevents%2Fev-1');
    expect(await screen.findByRole('link', { name: 'Sign in now' })).toHaveAttribute('href', '/login?next=%2Fevents%2Fev-1');
    fireEvent.change(screen.getByLabelText(/Full name|^Name/i), { target: { value: 'Nguyen An' } });
    fireEvent.change(screen.getByLabelText(/^Email/i), { target: { value: 'an@example.com' } });
    fireEvent.change(screen.getByLabelText(/^Password/i), { target: { value: 'StrongPass123!' } });
    fireEvent.click(screen.getByRole('button', { name: 'Register' }));
    expect(await screen.findByRole('link', { name: 'Go to sign in' })).toHaveAttribute('href', '/login?next=%2Fevents%2Fev-1');
    expect(screen.getByRole('link', { name: 'Resend verification email' })).toHaveAttribute('href', '/verify-email?next=%2Fevents%2Fev-1');
    expect(localStorage.getItem('fcaj:auth-return-path')).toContain('/events/ev-1');
  });

  it('Verify email sends the user to sign in with the remembered next', async () => {
    localStorage.setItem('fcaj:auth-return-path', JSON.stringify({ path: '/events/ev-1', at: Date.now() }));
    mockFetch();
    window.history.replaceState(null, '', '/verify-email?token=abc');
    renderAt('/verify-email?token=abc');
    expect(await screen.findByRole('link', { name: 'Sign in now' })).toHaveAttribute('href', '/login?next=%2Fevents%2Fev-1');
    expect(localStorage.getItem('fcaj:auth-return-path')).toBeNull();
  });
});

describe('round 2 · next with a token is cleaned before links and storage', () => {
  it('Register strips the token from next in its links and in localStorage', async () => {
    mockFetch();
    renderAt('/register?next=%2Fevents%2Fev-1%3Ftoken%3Dsecret');
    expect(await screen.findByRole('link', { name: 'Sign in now' })).toHaveAttribute('href', '/login?next=%2Fevents%2Fev-1');
    fireEvent.change(screen.getByLabelText(/Full name|^Name/i), { target: { value: 'Nguyen An' } });
    fireEvent.change(screen.getByLabelText(/^Email/i), { target: { value: 'an@example.com' } });
    fireEvent.change(screen.getByLabelText(/^Password/i), { target: { value: 'StrongPass123!' } });
    fireEvent.click(screen.getByRole('button', { name: 'Register' }));
    expect(await screen.findByRole('link', { name: 'Go to sign in' })).toHaveAttribute('href', '/login?next=%2Fevents%2Fev-1');
    expect(localStorage.getItem('fcaj:auth-return-path')).toContain('/events/ev-1');
    expect(localStorage.getItem('fcaj:auth-return-path')).not.toContain('secret');
  });

  it('Login does not link Register back to a token page', async () => {
    mockFetch();
    renderAt('/login?next=%2Freset-password%3Ftoken%3Dsecret');
    expect(await screen.findByRole('link', { name: /Need an account/ })).toHaveAttribute('href', '/register');
  });
});

describe('BUG-12: one-time tokens leave the address bar', () => {
  it.each([
    ['/verify-email?token=abc', '/api/v1/auth/verify-email'],
    ['/unsubscribe?token=abc', '/api/v1/notification-preferences/unsubscribe'],
    ['/reset-password?token=abc', null],
  ])('%s', async (entry, endpoint) => {
    const fetchMock = mockFetch((url) => (url === '/api/v1/notification-preferences/unsubscribe'
      ? new Response(JSON.stringify({ type: 'event_announcements', email_enabled: false }), { status: 200 })
      : undefined));
    window.history.replaceState(null, '', entry);
    renderAt(entry);
    await waitFor(() => expect(window.location.search).toBe(''));
    expect(window.location.pathname).toBe(entry.split('?')[0]);
    if (endpoint) {
      await waitFor(() => expect(fetchMock.mock.calls.some(([u]) => String(u) === endpoint)).toBe(true));
      const call = fetchMock.mock.calls.find(([u]) => String(u) === endpoint);
      expect(String(call?.[1]?.body)).toContain('abc');
    } else {
      // The reset form keeps using the token it read before the URL was cleaned.
      expect(screen.queryByLabelText('Password reset token')).toBeNull();
    }
  });
});

describe('rebase on main (#60/#61) · next survives the Google OAuth round trip', () => {
  function oauthFetch() {
    return mockFetch((url, method) => {
      if (url === '/api/v1/auth/bootstrap') {
        return new Response(JSON.stringify({ authenticated: false, user: null, csrf_token: 'p.boot', google_oauth_enabled: true }), { status: 200 });
      }
      if (url === '/api/v1/auth/oauth/google/start' && method === 'POST') {
        return new Response(JSON.stringify({ authorize_url: 'https://accounts.google.com/o/oauth2/v2/auth?x=1' }), { status: 200 });
      }
      return undefined;
    });
  }

  function bodies(fetchMock: ReturnType<typeof mockFetch>): Array<Record<string, unknown>> {
    return fetchMock.mock.calls
      .filter(([u]) => String(u) === '/api/v1/auth/oauth/google/start')
      .map(([, init]) => JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>);
  }

  it('Login sends the cleaned next as redirect_after', async () => {
    vi.spyOn(oauthRedirect, 'redirectToOAuthAuthorizeUrl').mockImplementation(() => undefined);
    const fetchMock = oauthFetch();
    renderAt('/login?next=%2Fevents%2Fev-1%3Ftab%3Da%26code%3Dsecret');
    fireEvent.click(await screen.findByRole('button', { name: /Continue with Google/i }));
    await waitFor(() => expect(bodies(fetchMock)).toHaveLength(1));
    expect(bodies(fetchMock)[0]).toMatchObject({ intent: 'login', redirect_after: '/events/ev-1?tab=a' });
  });

  it('Register sends next as redirect_after instead of /events', async () => {
    vi.spyOn(oauthRedirect, 'redirectToOAuthAuthorizeUrl').mockImplementation(() => undefined);
    const fetchMock = oauthFetch();
    renderAt('/register?next=%2Fevents%2Fev-1');
    fireEvent.click(await screen.findByRole('button', { name: /Sign up with Google/i }));
    await waitFor(() => expect(bodies(fetchMock)).toHaveLength(1));
    expect(bodies(fetchMock)[0]).toMatchObject({ intent: 'register', redirect_after: '/events/ev-1' });
  });

  it('Register keeps next after clearing oauth_error from the URL', async () => {
    vi.spyOn(oauthRedirect, 'redirectToOAuthAuthorizeUrl').mockImplementation(() => undefined);
    const fetchMock = oauthFetch();
    renderAt('/register?oauth_error=exchange_failed&next=%2Fevents%2Fev-1');
    fireEvent.click(await screen.findByRole('button', { name: /Sign up with Google/i }));
    await waitFor(() => expect(bodies(fetchMock)).toHaveLength(1));
    expect(bodies(fetchMock)[0]).toMatchObject({ redirect_after: '/events/ev-1' });
    expect(screen.getByRole('link', { name: 'Sign in now' })).toHaveAttribute('href', '/login?next=%2Fevents%2Fev-1');
  });

  it('Login without next sends the default /events', async () => {
    vi.spyOn(oauthRedirect, 'redirectToOAuthAuthorizeUrl').mockImplementation(() => undefined);
    const fetchMock = oauthFetch();
    renderAt('/login?next=%2F%2Fevil.test');
    fireEvent.click(await screen.findByRole('button', { name: /Continue with Google/i }));
    await waitFor(() => expect(bodies(fetchMock)).toHaveLength(1));
    expect(bodies(fetchMock)[0]).toMatchObject({ redirect_after: '/events' });
  });

  it('the Google MFA callback /login?mfa=pending&next=… returns to next after the code', async () => {
    mockFetch((url, method) => {
      if (url === '/api/v1/auth/bootstrap') {
        return new Response(JSON.stringify({ authenticated: false, user: null, csrf_token: 'p.boot', google_oauth_enabled: true, mfa_pending: true }), { status: 200 });
      }
      if (url === '/api/v1/auth/login/mfa' && method === 'POST') {
        return new Response(JSON.stringify({ csrf_token: 'a.s', user: { id: 'u-1', email: 'a@example.com', name: 'A', role: 'user', status: 'active', email_verified: true, has_password: false, mfa_enabled: true, profile: { complete: true, missing_fields: [] } } }), { status: 200 });
      }
      return undefined;
    });
    renderAt('/login?mfa=pending&next=%2Fevents%2Fev-1');
    fireEvent.change(await screen.findByLabelText(/6-digit verification code/i), { target: { value: '123456' } });
    fireEvent.click(screen.getByRole('button', { name: /Verify and sign in/i }));
    expect(await screen.findByTestId('echo')).toHaveTextContent('/events/ev-1');
  });
});

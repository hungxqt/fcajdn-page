import { afterEach, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { LoginPage } from '../../pages/auth/LoginPage';
import { clearCsrfToken } from '../csrf';

const user = {
  id: 'ux5-user',
  email: 'guest@example.test',
  name: 'Local guest',
  role: 'user',
  status: 'active',
  email_verified: true,
};

function Destination() {
  const { pathname, search } = useLocation();
  return <output data-testid="destination">{pathname + search}</output>;
}

function openLogin(path: string) {
  let loginRequests = 0;
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = new URL(String(input), 'https://example.test');
    if (url.pathname === '/api/v1/auth/bootstrap') {
      const authenticated = loginRequests > 0;
      return Response.json({
        authenticated,
        user: authenticated ? user : null,
        csrf_token: authenticated ? 'session.csrf' : 'guest.csrf',
      });
    }
    if (url.pathname === '/api/v1/auth/login' && init?.method === 'POST') {
      loginRequests += 1;
      return Response.json({ status: 'authenticated', user, csrf_token: 'session.csrf' });
    }
    if (url.pathname === '/api/v1/me' && loginRequests > 0) return Response.json(user);
    return Response.json({ error: 'missing' }, { status: url.pathname === '/api/v1/me' ? 401 : 404 });
  });
  render(
    <MemoryRouter initialEntries={[path]}>
      <AuthProvider>
        <Routes>
          <Route path="/login" element={<LoginPage />} />
          <Route path="*" element={<Destination />} />
        </Routes>
      </AuthProvider>
    </MemoryRouter>,
  );
  return () => loginRequests;
}

afterEach(() => {
  vi.restoreAllMocks();
  clearCsrfToken();
  localStorage.clear();
  sessionStorage.clear();
});

it.each([
  ['/series', '/series'],
  ['/series/series-1?view=events', '/series/series-1?view=events'],
  ['/topic-bank', '/topic-bank'],
  ['/topic-bank/topic-1?view=all', '/topic-bank/topic-1?view=all'],
  ['/speakers/speaker-1', '/speakers/speaker-1'],
  ['/certificates/cert-1', '/certificates/cert-1'],
  ['/events/event-1?apply=1&%74oken=secret', '/events/event-1?apply=1'],
  ['//outside.test/series', '/events'],
])('returns from a password sign-in to %s', async (next, destination) => {
  const loginRequests = openLogin(`/login?next=${encodeURIComponent(next)}`);
  fireEvent.change(await screen.findByRole('textbox', { name: 'Email' }), { target: { value: user.email } });
  fireEvent.change(screen.getByLabelText(/^Password\s*\*$/), { target: { value: 'local password' } });
  fireEvent.click(screen.getByRole('button', { name: 'Sign in' }));
  expect((await screen.findByTestId('destination')).textContent).toBe(destination);
  expect(screen.queryByRole('button', { name: 'Sign in' })).not.toBeInTheDocument();
  expect(loginRequests()).toBe(1);
});

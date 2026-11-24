import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { StrictMode } from 'react';
import { cleanup, render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { clearCsrfToken } from '../../lib/csrf';
import { VerifyEmailPage } from './VerifyEmailPage';

beforeEach(() => {
  clearCsrfToken();
});

afterEach(() => {
  cleanup();
  clearCsrfToken();
  vi.restoreAllMocks();
});

describe('VerifyEmailPage', () => {
  it('submits a single-use token once even when StrictMode runs the effect twice', async () => {
    const calls: string[] = [];
    let verifyCount = 0;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input);
      calls.push(url);
      if (url === '/api/v1/auth/csrf') {
        return new Response(JSON.stringify({ csrf_token: 'p.verify-csrf' }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        });
      }
      verifyCount += 1;
      // The second submission of a single-use token would be rejected by the API.
      return verifyCount === 1
        ? new Response('{}', { status: 200, headers: { 'Content-Type': 'application/json' } })
        : new Response(JSON.stringify({ error: 'invalid_token', description: 'invalid' }), { status: 400, headers: { 'Content-Type': 'application/json' } });
    });
    render(<StrictMode><MemoryRouter initialEntries={['/verify-email?token=abc']}><VerifyEmailPage /></MemoryRouter></StrictMode>);
    expect(await screen.findByText(/email (has been )?verified|verified/i)).toBeInTheDocument();
    expect(calls.filter((url) => url.includes('/auth/verify-email'))).toHaveLength(1);
    expect(screen.queryByText(/invalid or has expired/i)).not.toBeInTheDocument();
  });
});

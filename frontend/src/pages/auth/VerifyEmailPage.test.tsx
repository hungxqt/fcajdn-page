import { afterEach, describe, expect, it, vi } from 'vitest';
import { StrictMode } from 'react';
import { cleanup, render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { VerifyEmailPage } from './VerifyEmailPage';

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

describe('VerifyEmailPage', () => {
  it('submits a single-use token once even when StrictMode runs the effect twice', async () => {
    const calls: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      calls.push(String(input));
      // The second submission of a single-use token would be rejected by the API.
      return calls.length === 1
        ? new Response('{}', { status: 200, headers: { 'Content-Type': 'application/json' } })
        : new Response(JSON.stringify({ error: 'invalid_token', description: 'invalid' }), { status: 400, headers: { 'Content-Type': 'application/json' } });
    });
    render(<StrictMode><MemoryRouter initialEntries={['/verify-email?token=abc']}><VerifyEmailPage /></MemoryRouter></StrictMode>);
    expect(await screen.findByText(/email (has been )?verified|verified/i)).toBeInTheDocument();
    expect(calls.filter((url) => url.includes('/auth/verify-email'))).toHaveLength(1);
    expect(screen.queryByText(/invalid or has expired/i)).not.toBeInTheDocument();
  });
});

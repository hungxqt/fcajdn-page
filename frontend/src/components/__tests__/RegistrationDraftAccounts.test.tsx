import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, type RenderResult } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider, useAuth } from '../../context/AuthContext';
import * as accountContext from '../../lib/accountContext';
import { clearCsrfToken } from '../../lib/csrf';
import { eventStreamManager } from '../../lib/eventStream';
import { resetRequestIdentityForTests } from '../../lib/requestIdentity';
import { EventDetailPage } from '../../pages/public/EventDetailPage';
import type { UserView } from '../../types/api';

const futureIso = (hours: number) => new Date(Date.now() + hours * 3_600_000).toISOString();

function makeUser(id: string, email: string): UserView {
  return {
    id, email, name: id, role: 'user', status: 'active', email_verified: true,
    created_at: '2026-11-01T00:00:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-11-01T00:00:00Z' },
    verification: { status: 'verified', method: 'email_link', verified_at: '2026-11-01T00:00:00Z' },
    pending_email_change: null, avatar_version: '0', avatar: null, mfa_enabled: false, mfa_enabled_at: null, has_password: true,
    headline: null, default_speaker_bio: null, github_url: null, linkedin_url: null, website_url: null,
    technical_interests: [],
    personalization_enabled: true,
    profile: {
      occupation_status: 'student', school_name: 'S', cloud_experience_band: 'lt_1', job_title: null, company_name: null,
      linkedin_url: 'https://www.linkedin.com/in/x', facebook_url: 'https://www.facebook.com/x', complete: true, missing_fields: [],
    },
  };
}

const EVENT = {
  id: 'ev-1', title: 'Shared Event', description: 'd', status: 'published',
  starts_at: futureIso(48), ends_at: futureIso(52), timezone: 'Asia/Ho_Chi_Minh',
  location: { type: 'online', venue_name: null, venue_address: null, online_url: null },
  capacity: 50, registered_count: 1, seats_remaining: 49, registration_opens_at: null,
  registration_closes_at: futureIso(47), registration_window: { opens_at: null, closes_at: futureIso(47), is_open: true },
  speaker_application_window: { enabled: false, closes_at: null, is_open: false },
  max_speakers: null, approved_speaker_count: 0, banner_version: '0', banner: null, intake_questions: [],
  viewer: { can_manage: false, participation: null, attendee_participation: null, speaker_participation: null, co_speaker_participation: null, staff_role: null },
};

const userA = makeUser('user-a', 'a@example.com');
const userB = makeUser('user-b', 'b@example.com');
const DRAFT_A = 'fcaj:registration-draft:user-a:ev-1';
const DRAFT_B = 'fcaj:registration-draft:user-b:ev-1';

interface FakeServer {
  signedIn: UserView | null;
  loginAs: UserView | null;
  multiAccount: { enabled: boolean; account_count?: number };
}

function installServer(server: FakeServer) {
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = typeof input === 'string' ? input : input.toString();
    const method = init?.method ?? 'GET';
    if (url === '/api/v1/auth/bootstrap') {
      return new Response(JSON.stringify({
        authenticated: Boolean(server.signedIn), user: server.signedIn, csrf_token: 'p.boot',
        multi_account: server.multiAccount,
      }), { status: 200 });
    }
    if (url === '/api/v1/auth/logout') { server.signedIn = null; return new Response(null, { status: 204 }); }
    if (url === '/api/v1/auth/csrf') return new Response(JSON.stringify({ csrf_token: 'p.csrf' }), { status: 200 });
    if (url === '/api/v1/auth/login' && method === 'POST') {
      server.signedIn = server.loginAs;
      return new Response(JSON.stringify({ csrf_token: 'a.b', user: server.signedIn }), { status: 200 });
    }
    if (url === '/api/v1/events/ev-1') return new Response(JSON.stringify(EVENT), { status: 200 });
    if (url.startsWith('/api/v1/events/ev-1/program')) {
      return new Response(JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } }), { status: 200 });
    }
    if (url.startsWith('/api/v1/me/registrations')) {
      return new Response(JSON.stringify({ data: [], meta: { page: 1, page_size: 1, total_items: 0, total_pages: 1 } }), { status: 200 });
    }
    return new Response('{}', { status: 404 });
  });
}

function Controls() {
  const { login, logout, user } = useAuth();
  return (
    <div>
      <span data-testid="who">{user?.id ?? 'guest'}</span>
      <button type="button" onClick={() => void login('b@example.com', 'Password123!')}>LoginB</button>
      <button type="button" onClick={() => void logout()}>Logout</button>
    </div>
  );
}

function openPage(): RenderResult {
  return render(
    <MemoryRouter initialEntries={['/events/ev-1']}>
      <AuthProvider>
        <Controls />
        <Routes><Route path="/events/:eventId" element={<EventDetailPage />} /></Routes>
      </AuthProvider>
    </MemoryRouter>,
  );
}

/** A full page load (after a switch): a new page instance with fresh in-memory state. */
function reloadPage(view: RenderResult): RenderResult {
  view.unmount();
  accountContext.resetAccountContextForTests();
  resetRequestIdentityForTests();
  eventStreamManager.reset();
  clearCsrfToken();
  return openPage();
}

async function openReasonField(): Promise<HTMLElement> {
  fireEvent.click((await screen.findAllByRole('button', { name: 'Apply to attend' }))[0]);
  return screen.findByLabelText(/Reason for attending/i);
}

async function typeReason(text: string) {
  fireEvent.change(await openReasonField(), { target: { value: text } });
  fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
}

function draftKeys(): string[] {
  return Object.keys(sessionStorage).filter((k) => k.includes('registration-draft')).sort();
}

beforeEach(() => {
  clearCsrfToken();
  localStorage.clear();
  sessionStorage.clear();
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  eventStreamManager.reset();
  clearCsrfToken();
  sessionStorage.clear();
});

describe('registration draft between accounts', () => {
  it('MA-T4-06: B never loads A\'s draft, A finds it after switching back, and A\'s sign-out removes it while B\'s stays', async () => {
    const server: FakeServer = { signedIn: userA, loginAs: null, multiAccount: { enabled: true, account_count: 2 } };
    installServer(server);
    let view = openPage();
    await waitFor(() => expect(screen.getByTestId('who')).toHaveTextContent('user-a'));
    await typeReason('A private reason for attending');
    expect(draftKeys()).toEqual([DRAFT_A]);

    // Switch to B: the browser now holds B and the tab loads again.
    server.signedIn = userB;
    view = reloadPage(view);
    await waitFor(() => expect(screen.getByTestId('who')).toHaveTextContent('user-b'));
    const reasonAsB = await openReasonField();
    expect(reasonAsB).toHaveValue('');
    fireEvent.change(reasonAsB, { target: { value: 'B reason' } });
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    // Both accounts are signed in on this browser, so A's draft is kept.
    expect(draftKeys()).toEqual([DRAFT_A, DRAFT_B]);

    // Switch back to A: the draft is restored.
    server.signedIn = userA;
    view = reloadPage(view);
    await waitFor(() => expect(screen.getByTestId('who')).toHaveTextContent('user-a'));
    expect(await openReasonField()).toHaveValue('A private reason for attending');
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));

    // A signs out while B stays signed in on this browser.
    server.multiAccount = { enabled: true, account_count: 1 };
    fireEvent.click(screen.getByRole('button', { name: 'Logout' }));
    await waitFor(() => expect(screen.getByTestId('who')).toHaveTextContent('guest'));
    expect(draftKeys()).toEqual([DRAFT_B]);
    view.unmount();
  });

  it('one account per browser: A signs out and loses the draft; signing in as B reloads the tab first, and B starts empty', async () => {
    const server: FakeServer = { signedIn: userA, loginAs: userB, multiAccount: { enabled: false } };
    installServer(server);
    const navigate = vi.spyOn(accountContext, 'hardNavigate').mockImplementation(() => undefined);
    let view = openPage();
    await waitFor(() => expect(screen.getByTestId('who')).toHaveTextContent('user-a'));
    await typeReason('A private reason for attending');

    fireEvent.click(screen.getByRole('button', { name: 'Logout' }));
    await waitFor(() => expect(screen.getByTestId('who')).toHaveTextContent('guest'));
    expect(draftKeys()).toEqual([]);

    // This tab rendered A, so it reloads before it shows B (MA-T3-14).
    fireEvent.click(screen.getByRole('button', { name: 'LoginB' }));
    await waitFor(() => expect(navigate).toHaveBeenCalled());
    expect(screen.queryByTestId('who')).toBeNull();

    view = reloadPage(view);
    await waitFor(() => expect(screen.getByTestId('who')).toHaveTextContent('user-b'));
    expect(await openReasonField()).toHaveValue('');
    view.unmount();
  });
});

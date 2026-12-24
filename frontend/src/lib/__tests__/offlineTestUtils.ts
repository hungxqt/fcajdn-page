/**
 * Test harness for the offline check-in store v2 (ADR-multi-account 3.10): a Map backend that
 * survives a simulated restart, a manual device and monotonic clock, identities and packs.
 */
import { vi } from 'vitest';
import { applyBootstrapIdentity, resetAccountContextForTests } from '../accountContext';
import { resetRequestIdentityForTests } from '../requestIdentity';
import {
  noteServerDate,
  resetOfflineClockForTests,
  setOfflineClockSourcesForTests,
} from '../offlineClock';
import { resetOfflineCheckInStoreForTests, sha256TicketCode } from '../offlineCheckInStore';
import { resetOfflineSessionForTests } from '../offlineSession';
import { setOfflineProbeOverrideForTests } from '../offlineStoreProbe';
import {
  createMemoryOfflineStoreBackend,
  setOfflineStoreBackendForTests,
  type MemoryOfflineStoreData,
  type OfflineStoreBackend,
} from '../offlineStoreBackend';
import { resetLegacyMoveForTests } from '../offlineLegacyMove';
import { resetOfflineSyncForTests } from '../offlineSync';
import type { CheckInPackResponse, SyncCheckInsResponse, UserView } from '../../types/api';

export const OWNER_A = '11111111-1111-4111-8111-111111111111';
export const OWNER_B = '22222222-2222-4222-8222-222222222222';
export const EVENT_E = 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa';
export const EVENT_F = 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb';

export const HOUR = 60 * 60 * 1000;
export const DAY = 24 * HOUR;

/** Device wall clock and monotonic clock; they move together unless a test changes the wall clock. */
export class TestClock {
  wall: number;
  monotonic = 1_000;

  constructor(start: number) {
    this.wall = start;
  }

  advance(ms: number): void {
    this.wall += ms;
    this.monotonic += ms;
  }

  /** The user changed the device clock (the monotonic clock does not move). */
  setWall(ms: number): void {
    this.wall = ms;
  }
}

export interface OfflineTestEnvironment {
  data: MemoryOfflineStoreData;
  backend: OfflineStoreBackend;
  clock: TestClock;
  /** Server time as the last response's `Date` header (second resolution). */
  confirmServerTime(serverMs?: number): void;
  /** A new page session on the same device: new store instance on the same data, new clock session. */
  restart(): void;
}

export function installOfflineTestEnvironment(
  startIso = '2026-12-20T09:00:00Z',
  options?: { realClock?: boolean },
): OfflineTestEnvironment {
  const data: MemoryOfflineStoreData = new Map();
  const clock = new TestClock(Date.parse(startIso));
  const install = () => {
    resetOfflineClockForTests();
    if (!options?.realClock) {
      setOfflineClockSourcesForTests({ wall: () => clock.wall, monotonic: () => clock.monotonic });
    }
    resetOfflineCheckInStoreForTests();
    resetOfflineSessionForTests();
    resetOfflineSyncForTests();
    resetLegacyMoveForTests();
    // The injected backend is this device's offline data (jsdom has no IndexedDB to probe).
    setOfflineProbeOverrideForTests(true);
    const backend = createMemoryOfflineStoreBackend(data);
    setOfflineStoreBackendForTests(backend);
    return backend;
  };
  const env: OfflineTestEnvironment = {
    data,
    backend: install(),
    clock,
    confirmServerTime(serverMs = clock.wall) {
      noteServerDate(new Date(serverMs).toUTCString());
    },
    restart() {
      resetAccountContextForTests();
      resetRequestIdentityForTests();
      env.backend = install();
    },
  };
  return env;
}

export function uninstallOfflineTestEnvironment(): void {
  setOfflineStoreBackendForTests(null);
  setOfflineProbeOverrideForTests(null);
  resetOfflineClockForTests();
  resetOfflineCheckInStoreForTests();
  resetOfflineSessionForTests();
  resetOfflineSyncForTests();
  resetLegacyMoveForTests();
}

/** This tab now shows `pid` (a fresh page instance, as after a reload). */
export function actAs(pid: string): void {
  resetAccountContextForTests();
  applyBootstrapIdentity(pid);
}

export function actAsGuest(): void {
  resetAccountContextForTests();
  applyBootstrapIdentity('anonymous');
}

export const TICKET_CODES = [
  '112233445566778899AA',
  'AABBCCDDEEFF00112233',
  '0123456789ABCDEF0123',
  'FEDCBA98765432100123',
] as const;

export const GUEST_NAMES = ['Tran Thi B', 'Nguyen Van C', 'Le Thi D', 'Pham Van E'] as const;

/** A check-in pack whose check-in is open at `nowMs` and whose sync closes 24 h after the end. */
export async function makePack(
  eventId: string,
  nowMs: number,
  options?: { endsInMs?: number; codes?: readonly string[] },
): Promise<CheckInPackResponse> {
  const codes = options?.codes ?? TICKET_CODES;
  const endsAt = nowMs + (options?.endsInMs ?? 2 * HOUR);
  const entries = await Promise.all(
    codes.map(async (code, index) => ({
      ticket_code_hash: await sha256TicketCode(code),
      participant_name: GUEST_NAMES[index % GUEST_NAMES.length],
      masked_email: `g***${index}@example.com`,
      affiliation: index === 0 ? 'FCAJ' : null,
      type: 'attendee' as const,
      checked_in_at: null,
    })),
  );
  return {
    event: {
      id: eventId,
      title: `Event ${eventId.slice(0, 4)}`,
      starts_at: new Date(nowMs - HOUR).toISOString(),
      ends_at: new Date(endsAt).toISOString(),
      check_in_opens_at: new Date(nowMs - 3 * HOUR).toISOString(),
      check_in_closes_at: new Date(endsAt).toISOString(),
      sync_closes_at: new Date(endsAt + DAY).toISOString(),
    },
    generated_at: new Date(nowMs).toISOString(),
    entries,
  };
}

/** Raw stored values of one store of the Map backend. */
export function storeEntries(data: MemoryOfflineStoreData, store: string): Array<[string, unknown]> {
  return Array.from(data.get(store)?.entries() ?? []);
}

export function pendingRecordsOf(data: MemoryOfflineStoreData, owner: string): Array<Record<string, unknown>> {
  return storeEntries(data, 'pending')
    .filter(([key]) => key.startsWith(`${owner}:`))
    .map(([, value]) => value as Record<string, unknown>);
}

export function makeTestUser(id: string, name: string, status: UserView['status'] = 'active'): UserView {
  return {
    id,
    email: `${name.toLowerCase().replace(/\s+/g, '.')}@example.com`,
    name,
    role: 'user',
    status,
    email_verified: true,
    created_at: '2026-11-01T00:00:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-11-01T00:00:00Z' },
    verification: { status: 'verified', method: 'email_link', verified_at: '2026-11-01T00:00:00Z' },
    pending_email_change: null,
    avatar_version: '0',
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
      complete: true,
      missing_fields: [],
    },
  } as UserView;
}

export interface RecordedRequest {
  method: string;
  url: string;
  headers: Headers;
  body: unknown;
}

export type FakeResponder = (request: RecordedRequest) => Response | Promise<Response> | undefined;

/** The server and cookie jar behind one browser, as far as the offline flows need. */
export interface OfflineFakeServer {
  cookieUser: UserView | null;
  multiAccount: { enabled: boolean; account_count?: number };
  sessionExpiresIn: number;
  requests: RecordedRequest[];
  /** Checked first; the first one that answers wins. */
  responders: FakeResponder[];
  syncRequests(): RecordedRequest[];
}

function dateHeader(env: OfflineTestEnvironment): Record<string, string> {
  return { date: new Date(env.clock.wall).toUTCString() };
}

/** Default answer of `POST .../check-ins/sync`: every entry checked in at its scan time. */
export function checkedInReport(body: unknown): SyncCheckInsResponse {
  const entries = ((body as { entries?: Array<{ ticket_id: string; method: string; scanned_at: string }> })?.entries ?? []);
  return {
    checked_in_count: entries.length,
    already_checked_in_count: 0,
    conflict_count: 0,
    results: entries.map((entry, index) => ({
      ticket_id: entry.ticket_id.replace(/^EH1:/, ''),
      outcome: 'checked_in' as const,
      reason: null,
      receipt: {
        result: 'checked_in' as const,
        ticket_id: entry.ticket_id,
        participant: { name: 'Guest', type: 'attendee' as const },
        check_in: {
          id: `ci-${index}`,
          method: entry.method as 'qr' | 'manual',
          checked_in_at: entry.scanned_at,
          checked_in_by: { id: 'staff', name: 'Staff' },
        },
      },
    })),
    summary: { checked_in_total: entries.length, checked_in_attendees: entries.length, checked_in_speakers: 0 },
  } as SyncCheckInsResponse;
}

export function installOfflineServer(env: OfflineTestEnvironment, initial: UserView | null): OfflineFakeServer {
  const server: OfflineFakeServer = {
    cookieUser: initial,
    multiAccount: { enabled: false },
    sessionExpiresIn: 8 * 3600,
    requests: [],
    responders: [],
    syncRequests: () => server.requests.filter((r) => r.method === 'POST' && r.url.endsWith('/check-ins/sync')),
  };
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url;
    const method = (init?.method ?? 'GET').toUpperCase();
    let body: unknown = null;
    if (typeof init?.body === 'string') {
      try {
        body = JSON.parse(init.body);
      } catch {
        body = init.body;
      }
    }
    const request: RecordedRequest = { method, url, headers: new Headers(init?.headers), body };
    server.requests.push(request);
    for (const responder of server.responders) {
      const answer = await responder(request);
      if (answer) return answer;
    }
    const current = server.cookieUser;
    if (url === '/api/v1/auth/bootstrap') {
      return Response.json(
        {
          authenticated: Boolean(current),
          user: current,
          csrf_token: current ? `a.${current.id}` : 'p.guest',
          google_oauth_enabled: false,
          kiosk_locked_event_id: null,
          multi_account: server.multiAccount,
          ...(current ? { session_expires_in: server.sessionExpiresIn } : {}),
        },
        { headers: dateHeader(env) },
      );
    }
    if (url === '/api/v1/auth/csrf') {
      return Response.json({ csrf_token: current ? `a.${current.id}` : 'p.guest' }, { headers: dateHeader(env) });
    }
    if ((url === '/api/v1/auth/logout' || url === '/api/v1/auth/logout-all') && method === 'POST') {
      server.cookieUser = null;
      return new Response(null, { status: 204, headers: dateHeader(env) });
    }
    if (method === 'POST' && url.endsWith('/check-ins/sync')) {
      return Response.json(checkedInReport(body), { headers: dateHeader(env) });
    }
    if (method === 'POST' && url === '/api/v1/me/offline-check-ins/discards') {
      return new Response(null, { status: 204, headers: dateHeader(env) });
    }
    const eventMatch = /^\/api\/v1\/events\/([^/?]+)$/.exec(url);
    if (method === 'GET' && eventMatch) {
      return Response.json(
        { id: eventMatch[1], title: `Event ${eventMatch[1].slice(0, 4)}`, ends_at: new Date(env.clock.wall + 2 * HOUR).toISOString() },
        { headers: dateHeader(env) },
      );
    }
    return Response.json({ error: 'not_found' }, { status: 404, headers: dateHeader(env) });
  });
  return server;
}

export function jsonError(status: number, error: string, errors?: Record<string, unknown>): Response {
  return Response.json({ error, description: error, ...(errors ? { errors } : {}) }, { status });
}

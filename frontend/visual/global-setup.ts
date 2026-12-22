import fs from 'node:fs';
import path from 'node:path';

/**
 * Logs in as dev.user / dev.admin through the API and discovers one real record
 * per `:id` route. Result goes to visual/.cache/state.json (git-ignored).
 * Tokens are reused while they have more than 2 h left, so repeated runs do not
 * change `last_login_at` or write extra audit rows.
 */
const API_URL = process.env.API_URL ?? 'http://localhost:5150';
const PASSWORD = process.env.VISUAL_PASSWORD;

function assertSafeConfig(): string {
  if (!PASSWORD) {
    throw new Error(
      'VISUAL_PASSWORD is not set. Set it to the password of the local dev.user and dev.admin accounts (see visual/README.md).',
    );
  }
  let host: string;
  try {
    host = new URL(API_URL).hostname;
  } catch {
    throw new Error(`API_URL is not a valid URL: ${API_URL}`);
  }
  if (!['localhost', '127.0.0.1', '[::1]', '::1'].includes(host)) {
    throw new Error(`API_URL must point to a loopback host (localhost, 127.0.0.1, ::1); got "${host}". The harness logs in with dev accounts and must only run against a local backend.`);
  }
  return PASSWORD;
}
const ACCOUNTS = {
  user: 'dev.user@example.com',
  admin: 'dev.admin@example.com',
} as const;

const cacheDir = path.join(import.meta.dirname, '.cache');
const stateFile = path.join(cacheDir, 'state.json');

export interface VisualSession {
  cookieName: string;
  cookieValue: string;
  expiresAtMs: number;
}

export interface VisualState {
  sessions: Record<'user' | 'admin', VisualSession>;
  ids: {
    eventInPerson: string;
    eventOnline: string;
    eventHybrid: string;
    eventDraft: string | null;
    /** dev.user's pending registration (admin detail page). */
    registration: string | null;
    /** dev.user's approved registration = participation id of the ticket page. */
    ticketParticipation: string | null;
    /** dev.user's speaker submission (user and admin detail pages). */
    submission: string | null;
    user: string | null;
    /** Slug of a series (the series detail route accepts the slug). */
    series: string | null;
    topic: string | null;
    /** dev.user, shown on the public speaker and member pages. */
    speaker: string | null;
    member: string | null;
    /** Top 1 of the all-time community leaderboard (contribution page). */
    leaderMember: string | null;
  };
}

async function api<T>(url: string, init?: RequestInit): Promise<T> {
  const res = await fetch(`${API_URL}${url}`, init);
  if (!res.ok) throw new Error(`${init?.method ?? 'GET'} ${url} -> ${res.status} ${await res.text()}`);
  return (await res.json()) as T;
}

function readCached(): VisualState | null {
  try {
    return JSON.parse(fs.readFileSync(stateFile, 'utf8')) as VisualState;
  } catch {
    return null;
  }
}

function parseSetCookiePair(headers: Headers, expectedName?: string): { name: string; value: string; maxAgeSec: number | null } | null {
  const rawList = typeof headers.getSetCookie === 'function' ? headers.getSetCookie() : [];
  for (const header of rawList) {
    const segments = header.split(';').map((s) => s.trim());
    const first = segments[0] ?? '';
    const eq = first.indexOf('=');
    if (eq <= 0) continue;
    const name = first.slice(0, eq).trim();
    const value = first.slice(eq + 1).trim();
    if (!value) continue;
    if (expectedName && name !== expectedName) continue;
    let maxAgeSec: number | null = null;
    for (const attr of segments.slice(1)) {
      const [k, v] = attr.split('=', 2);
      if (k?.trim().toLowerCase() === 'max-age' && v) {
        const parsed = Number(v.trim());
        if (Number.isFinite(parsed)) maxAgeSec = parsed;
      }
    }
    if (maxAgeSec === 0) continue;
    return { name, value, maxAgeSec };
  }
  return null;
}

async function loginRole(role: 'user' | 'admin', cached: VisualState | null): Promise<VisualSession> {
  const hit = cached?.sessions?.[role];
  if (hit && hit.expiresAtMs - Date.now() > 2 * 3600 * 1000) {
    const check = await fetch(`${API_URL}/api/v1/me`, {
      headers: { cookie: `${hit.cookieName}=${hit.cookieValue}` },
    });
    if (check.ok) return hit;
  }

  const origin = new URL(API_URL).origin;
  const csrfRes = await fetch(`${API_URL}/api/v1/auth/csrf`);
  if (!csrfRes.ok) {
    throw new Error(`GET /api/v1/auth/csrf -> ${csrfRes.status} ${await csrfRes.text()}`);
  }
  const csrfJson = (await csrfRes.json()) as { csrf_token?: string };
  if (!csrfJson.csrf_token) {
    throw new Error('GET /api/v1/auth/csrf omitted csrf_token');
  }
  const preCookie = parseSetCookiePair(csrfRes.headers);
  if (!preCookie) {
    throw new Error('GET /api/v1/auth/csrf omitted pre-auth CSRF cookie');
  }

  const loginRes = await fetch(`${API_URL}/api/v1/auth/login`, {
    method: 'POST',
    headers: {
      'content-type': 'application/json',
      origin,
      cookie: `${preCookie.name}=${preCookie.value}`,
      'x-csrf-token': csrfJson.csrf_token,
    },
    body: JSON.stringify({ email: ACCOUNTS[role], password: PASSWORD }),
  });
  if (!loginRes.ok) {
    throw new Error(`POST /api/v1/auth/login (${role}) -> ${loginRes.status} ${await loginRes.text()}`);
  }
  const sessionCookie =
    parseSetCookiePair(loginRes.headers, 'eh_session') ??
    parseSetCookiePair(loginRes.headers, '__Host-eh_session');
  if (!sessionCookie) {
    throw new Error(`POST /api/v1/auth/login (${role}) omitted HttpOnly session Set-Cookie`);
  }
  const ttlSec = sessionCookie.maxAgeSec ?? 86_400;
  return {
    cookieName: sessionCookie.name,
    cookieValue: sessionCookie.value,
    expiresAtMs: Date.now() + ttlSec * 1000,
  };
}

interface Row {
  id: string;
  title?: string;
  email?: string;
  location?: { type: string };
  status?: string;
  event?: { title?: string };
}

export default async function globalSetup() {
  assertSafeConfig();
  const cached = readCached();
  const sessions = {
    user: await loginRole('user', cached),
    admin: await loginRole('admin', cached),
  };
  const auth = { cookie: `${sessions.admin.cookieName}=${sessions.admin.cookieValue}` };

  const events = await api<{ data: Row[] }>('/api/v1/events');
  const byType = (t: string) => {
    const hit = events.data.find((e) => e.location?.type === t);
    if (!hit) throw new Error(`No published ${t} event in seed data`);
    return hit.id;
  };
  const adminEvents = await api<{ data: Row[] }>('/api/v1/admin/events?page_size=100', { headers: auth });
  const draft = adminEvents.data.find((e) => e.status === 'draft');
  const userAuth = { cookie: `${sessions.user.cookieName}=${sessions.user.cookieValue}` };
  const myRegs = await api<{ data: Row[] }>('/api/v1/me/registrations?page_size=100', { headers: userAuth });
  const mySubs = await api<{ data: Row[] }>('/api/v1/me/speaker-submissions?page_size=100', { headers: userAuth });
  const users = await api<{ data: Row[] }>('/api/v1/admin/users', { headers: auth });
  const series = await api<{ data: Array<Row & { slug?: string }> }>('/api/v1/admin/series', { headers: auth });
  const topics = await api<{ data: Row[] }>('/api/v1/topic-bank', { headers: userAuth });
  const devUser = users.data.find((u) => u.email === ACCOUNTS.user)?.id ?? null;
  // The board answers 404 while the leaderboard switch is off; the contribution route is then skipped.
  const board = await fetch(`${API_URL}/api/v1/community/leaderboard`)
    .then((res) => (res.ok ? (res.json() as Promise<{ podium: Array<{ member: { id: string } }> }>) : null))
    .catch(() => null);

  const state: VisualState = {
    sessions,
    ids: {
      eventInPerson: byType('in_person'),
      eventOnline: byType('online'),
      eventHybrid: byType('hybrid'),
      eventDraft: draft?.id ?? null,
      registration: myRegs.data.find((r) => r.status === 'pending')?.id ?? null,
      ticketParticipation: myRegs.data.find((r) => r.status === 'registered')?.id ?? null,
      submission: mySubs.data[0]?.id ?? null,
      user: devUser,
      series: series.data.find((s) => s.slug)?.slug ?? null,
      topic: topics.data[0]?.id ?? null,
      speaker: devUser,
      member: devUser,
      leaderMember: board?.podium[0]?.member.id ?? null,
    },
  };
  fs.mkdirSync(cacheDir, { recursive: true });
  fs.writeFileSync(stateFile, JSON.stringify(state, null, 2));
}

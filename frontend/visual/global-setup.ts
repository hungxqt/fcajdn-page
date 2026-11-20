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

export interface VisualState {
  tokens: Record<'user' | 'admin', { accessToken: string; expiresAtMs: number }>;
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

async function token(role: 'user' | 'admin', cached: VisualState | null) {
  const hit = cached?.tokens?.[role];
  if (hit && hit.expiresAtMs - Date.now() > 2 * 3600 * 1000) return hit;
  const res = await api<{ access_token: string; expires_in: number }>('/api/v1/auth/login', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ email: ACCOUNTS[role], password: PASSWORD }),
  });
  return { accessToken: res.access_token, expiresAtMs: Date.now() + res.expires_in * 1000 };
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
  const tokens = { user: await token('user', cached), admin: await token('admin', cached) };
  const auth = { authorization: `Bearer ${tokens.admin.accessToken}` };

  const events = await api<{ data: Row[] }>('/api/v1/events');
  const byType = (t: string) => {
    const hit = events.data.find((e) => e.location?.type === t);
    if (!hit) throw new Error(`No published ${t} event in seed data`);
    return hit.id;
  };
  const adminEvents = await api<{ data: Row[] }>('/api/v1/admin/events?page_size=100', { headers: auth });
  const draft = adminEvents.data.find((e) => e.status === 'draft');
  const userAuth = { authorization: `Bearer ${tokens.user.accessToken}` };
  const myRegs = await api<{ data: Row[] }>('/api/v1/me/registrations?page_size=100', { headers: userAuth });
  const mySubs = await api<{ data: Row[] }>('/api/v1/me/speaker-submissions?page_size=100', { headers: userAuth });
  const users = await api<{ data: Row[] }>('/api/v1/admin/users', { headers: auth });

  const state: VisualState = {
    tokens,
    ids: {
      eventInPerson: byType('in_person'),
      eventOnline: byType('online'),
      eventHybrid: byType('hybrid'),
      eventDraft: draft?.id ?? null,
      registration: myRegs.data.find((r) => r.status === 'pending')?.id ?? null,
      ticketParticipation: myRegs.data.find((r) => r.status === 'registered')?.id ?? null,
      submission: mySubs.data[0]?.id ?? null,
      user: users.data.find((u) => u.email === ACCOUNTS.user)?.id ?? null,
    },
  };
  fs.mkdirSync(cacheDir, { recursive: true });
  fs.writeFileSync(stateFile, JSON.stringify(state, null, 2));
}

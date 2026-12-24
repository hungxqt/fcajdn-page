import { execFileSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { platform } from 'node:os';
import path from 'node:path';
import { expect, type APIRequestContext } from '@playwright/test';
import {
  BASE_URL,
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  apiLogin,
  apiRegisterAndVerify,
  uniqueEmail,
  type ApiSession,
} from './helpers';

export const LEADERBOARD_SWITCH = 'community_leaderboard_enabled';
export const INK_SWITCH = 'ink_theme_enabled';

export interface FixtureMember {
  id: string;
  name: string;
  email: string;
  password: string;
  session: ApiSession;
}

function setCookiePairs(res: Response): string[] {
  const raw = typeof res.headers.getSetCookie === 'function' ? res.headers.getSetCookie() : [];
  return raw.map((header) => header.split(';')[0]?.trim() ?? '').filter((pair) => pair.includes('='));
}

/** Consumes one `admin_security_action` password proof; returns headers that carry it in the step-up cookie. */
export async function apiStepUp(session: ApiSession, password = E2E_ADMIN_PASSWORD): Promise<Record<string, string>> {
  const res = await fetch(`${BASE_URL}/api/v1/me/step-up/verify`, {
    method: 'POST',
    headers: { ...session.headers, 'Content-Type': 'application/json' },
    body: JSON.stringify({ action: 'admin_security_action', current_password: password }),
  });
  expect(res.ok, `step-up verify failed: ${res.status}`).toBeTruthy();
  const pairs = setCookiePairs(res);
  expect(pairs.length, 'step-up verify set no cookie').toBeGreaterThan(0);
  return {
    ...session.headers,
    Cookie: [session.headers.Cookie, ...pairs].join('; '),
    'Content-Type': 'application/json',
  };
}

export async function apiAdminSession(request: APIRequestContext): Promise<ApiSession> {
  return apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
}

/** Public profile plus the leaderboard opt-in, through `PATCH /api/v1/me/member-profile`. */
export async function apiOptIn(session: ApiSession): Promise<void> {
  const res = await fetch(`${BASE_URL}/api/v1/me/member-profile`, {
    method: 'PATCH',
    headers: { ...session.headers, 'Content-Type': 'application/json' },
    body: JSON.stringify({ public_profile_enabled: true, leaderboard_opt_in: true }),
  });
  expect(res.ok, `PATCH /api/v1/me/member-profile failed: ${res.status}`).toBeTruthy();
}

export async function createMember(
  request: APIRequestContext,
  name: string,
  opts: { optIn?: boolean } = {},
): Promise<FixtureMember> {
  const creds = await apiRegisterAndVerify(request, { email: uniqueEmail('lb'), name });
  const session = await apiLogin(request, creds.email, creds.password);
  if (opts.optIn ?? true) await apiOptIn(session);
  return { id: session.userId, name, email: creds.email, password: creds.password, session };
}

export interface RecordOptions {
  points: number;
  /** ISO instant; defaults to now. */
  contributedAt?: string;
  description?: string;
  entryType?: 'award' | 'adjustment';
}

/** Records a special contribution (or an adjustment) through the admin API, with a fresh step-up proof. */
export async function apiRecordContribution(
  admin: ApiSession,
  memberId: string,
  opts: RecordOptions,
): Promise<{ operation_id: string; entries: Array<{ id: string }> }> {
  const headers = await apiStepUp(admin);
  const entryType = opts.entryType ?? 'award';
  const res = await fetch(`${BASE_URL}/api/v1/admin/contributions/members/${memberId}/entries`, {
    method: 'POST',
    headers,
    body: JSON.stringify({
      entry_type: entryType,
      kind: entryType === 'adjustment' ? 'adjustment' : 'special_contribution',
      points: opts.points,
      contributed_at: opts.contributedAt ?? new Date().toISOString(),
      event_id: null,
      public_description: opts.description ?? 'E2E community contribution',
      internal_reason: 'Playwright e2e fixture',
      idempotency_key: crypto.randomUUID(),
      evidence: [],
    }),
  });
  expect(res.ok, `record contribution failed: ${res.status} ${await res.clone().text()}`).toBeTruthy();
  return (await res.json()) as { operation_id: string; entries: Array<{ id: string }> };
}

interface FeatureSwitchesView {
  switches: Array<{ key: string; enabled: boolean }>;
}

export async function apiFeatureSwitch(admin: ApiSession, key: string): Promise<boolean> {
  const res = await fetch(`${BASE_URL}/api/v1/admin/settings/feature-switches`, { headers: admin.headers });
  expect(res.ok, `GET feature switches failed: ${res.status}`).toBeTruthy();
  const view = (await res.json()) as FeatureSwitchesView;
  const row = view.switches.find((s) => s.key === key);
  expect(row, `switch ${key} missing`).toBeTruthy();
  return row!.enabled;
}

/** Sets a runtime switch; the leaderboard switch needs a step-up proof, Ink doesn't. */
export async function apiSetFeatureSwitch(admin: ApiSession, key: string, enabled: boolean): Promise<void> {
  const headers =
    key === LEADERBOARD_SWITCH
      ? await apiStepUp(admin)
      : { ...admin.headers, 'Content-Type': 'application/json' };
  const res = await fetch(`${BASE_URL}/api/v1/admin/settings/feature-switches`, {
    method: 'PATCH',
    headers,
    body: JSON.stringify({ switch: key, enabled }),
  });
  expect(res.ok, `PATCH ${key}=${enabled} failed: ${res.status} ${await res.clone().text()}`).toBeTruthy();
}

/** Turns realtime and its community module on, as realtime-sse.spec.ts does. */
export async function apiEnableCommunityRealtime(admin: ApiSession): Promise<void> {
  const res = await fetch(`${BASE_URL}/api/v1/admin/settings/realtime`, {
    method: 'PATCH',
    headers: { ...admin.headers, 'Content-Type': 'application/json' },
    body: JSON.stringify({ enabled: true, modules: { 'realtime.community': true } }),
  });
  expect(res.ok, `PATCH realtime failed: ${res.status}`).toBeTruthy();
}

/** A fixture month that earlier runs are unlikely to share (contributions may be dated back to 2000). */
export function fixtureMonth(offset: number): { year: number; month: number; at: string } {
  const seed = Math.floor(Date.now() / 1000) + offset * 7919;
  const year = 2002 + (seed % 20);
  const month = 1 + (Math.floor(seed / 20) % 12);
  // 15th of the month at 10:00 Asia/Ho_Chi_Minh, well inside the business month.
  const at = new Date(Date.UTC(year, month - 1, 15, 3, 0, 0)).toISOString();
  return { year, month, at };
}

/**
 * Runs a backend CLI task (`event_platform-cli task <name> ...`) with this process's environment,
 * which in CI and locally is the e2e backend's environment. `E2E_CLI` overrides the binary path.
 */
export function runCliTask(name: string, args: string[] = []): string {
  const exe = platform() === 'win32' ? 'event_platform-cli.exe' : 'event_platform-cli';
  const root = path.resolve(import.meta.dirname, '..', '..');
  const cli = process.env.E2E_CLI ?? path.join(root, 'target', 'debug', exe);
  expect(existsSync(cli), `backend CLI not found at ${cli} (set E2E_CLI)`).toBeTruthy();
  // Loco reads config/ relative to the working directory: run from the repository root.
  return execFileSync(cli, ['task', name, ...args], {
    cwd: root,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
  });
}

/**
 * Creates and publishes an event that ends a few seconds from now, assigns staff, waits for its
 * end and completes it through the `complete_past_events` task.
 */
export async function createCompletedEventWithStaff(
  request: APIRequestContext,
  admin: ApiSession,
  title: string,
  staffIds: string[],
): Promise<string> {
  const startsAt = new Date(Date.now() + 6_000);
  const endsAt = new Date(startsAt.getTime() + 1_000);
  const createRes = await request.post(`${BASE_URL}/api/v1/admin/events`, {
    headers: admin.headers,
    data: {
      title,
      description: `Automated E2E contribution event ${title}.`,
      starts_at: startsAt.toISOString(),
      ends_at: endsAt.toISOString(),
      timezone: 'Asia/Ho_Chi_Minh',
      location: { type: 'in_person', venue_name: 'FCAJ E2E Hall', venue_address: 'Da Nang', online_url: null },
      capacity: 10,
      registration_closes_at: null,
      speaker_applications_enabled: false,
      speaker_application_closes_at: null,
      speaker_materials_closes_at: null,
      max_speakers: null,
    },
  });
  expect(createRes.ok(), `create event failed: ${createRes.status()} ${await createRes.text()}`).toBeTruthy();
  const { id } = (await createRes.json()) as { id: string };
  const pubRes = await request.post(`${BASE_URL}/api/v1/admin/events/${id}/publish`, { headers: admin.headers });
  expect(pubRes.ok(), `publish failed: ${pubRes.status()}`).toBeTruthy();
  for (const userId of staffIds) {
    const res = await request.post(`${BASE_URL}/api/v1/admin/events/${id}/staff`, {
      headers: admin.headers,
      data: { user_id: userId, staff_role: 'co_organizer' },
    });
    expect(res.ok(), `staff assign failed: ${res.status()} ${await res.text()}`).toBeTruthy();
  }
  const wait = endsAt.getTime() - Date.now() + 1_500;
  if (wait > 0) await new Promise((resolve) => setTimeout(resolve, wait));
  runCliTask('complete_past_events');
  const check = await request.get(`${BASE_URL}/api/v1/admin/events/${id}`, { headers: admin.headers });
  expect(check.ok()).toBeTruthy();
  expect(((await check.json()) as { status: string }).status).toBe('completed');
  return id;
}

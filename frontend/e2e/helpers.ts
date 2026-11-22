import { expect, type APIRequestContext, type Page } from '@playwright/test';

export const BASE_URL = (process.env.E2E_BASE_URL ?? 'http://127.0.0.1:5150').replace(/\/+$/, '');
export const MAILPIT_API_URL = (process.env.MAILPIT_API_URL ?? 'http://127.0.0.1:8025').replace(
  /\/+$/,
  '',
);
export const E2E_ADMIN_EMAIL = process.env.E2E_ADMIN_EMAIL ?? 'e2e-admin@example.test';
export const E2E_ADMIN_PASSWORD = process.env.E2E_ADMIN_PASSWORD ?? 'E2eAdminPassw0rd!';
export const E2E_USER_PASSWORD = process.env.E2E_USER_PASSWORD ?? 'E2eMemberPassw0rd!';

export interface CspViolationRecord {
  violatedDirective: string;
  effectiveDirective: string;
  blockedURI: string;
  sourceFile: string;
  lineNumber: number;
  columnNumber: number;
}

declare global {
  interface Window {
    __cspViolations?: CspViolationRecord[];
  }
}

const pageErrorsByPage = new WeakMap<Page, string[]>();

export async function attachCspAndErrorGuards(page: Page): Promise<void> {
  const errors: string[] = [];
  pageErrorsByPage.set(page, errors);

  page.on('pageerror', (err) => {
    errors.push(err.stack || err.message);
  });

  await page.addInitScript(() => {
    window.__cspViolations = [];
    document.addEventListener('securitypolicyviolation', (event) => {
      window.__cspViolations?.push({
        violatedDirective: event.violatedDirective,
        effectiveDirective: event.effectiveDirective,
        blockedURI: event.blockedURI,
        sourceFile: event.sourceFile,
        lineNumber: event.lineNumber,
        columnNumber: event.columnNumber,
      });
    });
  });
}

export async function assertCleanPage(page: Page, contextLabel?: string): Promise<void> {
  const label = contextLabel ?? page.url();
  const cspViolations = await page.evaluate(() => window.__cspViolations ?? []);
  const pageErrors = pageErrorsByPage.get(page) ?? [];

  expect(
    cspViolations,
    `Expected zero CSP violations on ${label}, found: ${JSON.stringify(cspViolations)}`,
  ).toEqual([]);
  expect(
    pageErrors,
    `Expected zero uncaught pageerror events on ${label}, found: ${JSON.stringify(pageErrors)}`,
  ).toEqual([]);
}

export async function assertNoHorizontalOverflow(page: Page, contextLabel?: string): Promise<void> {
  const label = contextLabel ?? page.url();
  const metrics = await page.evaluate(() => ({
    scrollWidth: document.documentElement.scrollWidth,
    innerWidth: window.innerWidth,
  }));
  expect(
    metrics.scrollWidth,
    `Expected no horizontal overflow on ${label} (scrollWidth=${metrics.scrollWidth}, innerWidth=${metrics.innerWidth})`,
  ).toBeLessThanOrEqual(metrics.innerWidth);
}

export interface MailpitMessage {
  ID: string;
  Subject: string;
  Text: string;
  HTML: string;
  To: Array<{ Address: string; Name: string }>;
}

export type MailpitHeaders = Record<string, string[]>;

export interface MailpitSearchResult {
  message: MailpitMessage;
  headers: MailpitHeaders;
}

export async function waitForMailpitMessage(
  request: APIRequestContext,
  recipientEmail: string,
  options?: {
    timeoutMs?: number;
    predicate?: (msg: MailpitMessage, headers: MailpitHeaders) => boolean;
  },
): Promise<MailpitSearchResult> {
  const timeoutMs = options?.timeoutMs ?? 25_000;
  const deadline = Date.now() + timeoutMs;

  while (Date.now() < deadline) {
    const searchRes = await request.get(
      `${MAILPIT_API_URL}/api/v1/search?query=${encodeURIComponent(`to:${recipientEmail}`)}`,
    );
    if (searchRes.ok()) {
      const found = (await searchRes.json()) as {
        messages?: Array<{ ID: string; Subject?: string }>;
      };
      for (const summary of found.messages ?? []) {
        const [msgRes, hdrRes] = await Promise.all([
          request.get(`${MAILPIT_API_URL}/api/v1/message/${encodeURIComponent(summary.ID)}`),
          request.get(`${MAILPIT_API_URL}/api/v1/message/${encodeURIComponent(summary.ID)}/headers`),
        ]);
        if (!msgRes.ok() || !hdrRes.ok()) continue;
        const message = (await msgRes.json()) as MailpitMessage;
        const headers = (await hdrRes.json()) as MailpitHeaders;
        if (!options?.predicate || options.predicate(message, headers)) {
          return { message, headers };
        }
      }
    }
    await new Promise((resolve) => setTimeout(resolve, 250));
  }

  throw new Error(`Timed out after ${timeoutMs}ms waiting for Mailpit message to ${recipientEmail}`);
}

export function extractVerificationPath(message: MailpitMessage): string {
  const body = `${message.Text}\n${message.HTML}`;
  const match = body.match(/https?:\/\/[^\s"'<>]+\/verify-email\?token=([A-Za-z0-9_-]+)/);
  if (!match) {
    throw new Error(`Could not locate /verify-email?token=... link in message ${message.ID}`);
  }
  return `/verify-email?token=${match[1]}`;
}

export function getHeaderValues(headers: MailpitHeaders, name: string): string[] {
  const target = name.toLowerCase();
  for (const [key, vals] of Object.entries(headers)) {
    if (key.toLowerCase() === target) {
      return vals;
    }
  }
  return [];
}

export function extractListUnsubscribeUri(headers: MailpitHeaders): string {
  const values = getHeaderValues(headers, 'List-Unsubscribe');
  for (const raw of values) {
    const match = raw.match(/<([^>]+)>/);
    if (match?.[1]) {
      return match[1];
    }
  }
  throw new Error(`List-Unsubscribe header URI not found in headers: ${JSON.stringify(headers)}`);
}

export function formatVietnamDatetimeLocal(date: Date): string {
  const formatter = new Intl.DateTimeFormat('en-US', {
    timeZone: 'Asia/Ho_Chi_Minh',
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    hourCycle: 'h23',
  });
  const parts = Object.fromEntries(
    formatter.formatToParts(date).map(({ type, value }) => [type, value]),
  );
  return `${parts.year}-${parts.month}-${parts.day}T${parts.hour}:${parts.minute}`;
}

export async function loginViaUi(page: Page, email: string, password: string): Promise<void> {
  await page.goto('/login');
  await page.locator('#login-email').fill(email);
  await page.locator('#login-password').fill(password);
  await page.locator('form button[type="submit"]').click();
  await page.waitForURL((url) => !url.pathname.startsWith('/login'));
}

export async function apiLogin(
  request: APIRequestContext,
  email: string,
  password: string,
): Promise<{ accessToken: string; userId: string }> {
  const res = await request.post(`${BASE_URL}/api/v1/auth/login`, {
    data: { email, password },
  });
  expect(res.ok(), `API login failed for ${email}: ${res.status()}`).toBeTruthy();
  const body = (await res.json()) as { access_token: string; user: { id: string } };
  return { accessToken: body.access_token, userId: body.user.id };
}

export async function apiRegisterAndVerify(
  request: APIRequestContext,
  opts: { email: string; name: string; password?: string; subscribe?: boolean },
): Promise<{ email: string; password: string; name: string }> {
  const password = opts.password ?? E2E_USER_PASSWORD;
  const regRes = await request.post(`${BASE_URL}/api/v1/auth/register`, {
    data: {
      email: opts.email,
      name: opts.name,
      password,
      subscribe_event_announcements: opts.subscribe ?? false,
    },
  });
  expect(regRes.ok(), `Register failed for ${opts.email}: ${regRes.status()}`).toBeTruthy();

  const { message } = await waitForMailpitMessage(request, opts.email, {
    predicate: (msg) => /\/verify-email\?token=/.test(`${msg.Text}\n${msg.HTML}`),
  });
  const path = extractVerificationPath(message);
  const token = new URLSearchParams(path.split('?')[1]).get('token');
  expect(token).toBeTruthy();

  const verifyRes = await request.post(`${BASE_URL}/api/v1/auth/verify-email`, {
    data: { token },
  });
  expect(verifyRes.ok(), `Verify failed for ${opts.email}: ${verifyRes.status()}`).toBeTruthy();
  return { email: opts.email, password, name: opts.name };
}

export async function apiCreateAndPublishEvent(
  request: APIRequestContext,
  adminToken: string,
  opts: { title: string; capacity?: number; startsInMinutes?: number },
): Promise<string> {
  const startsAt = new Date(Date.now() + (opts.startsInMinutes ?? 90) * 60_000);
  const endsAt = new Date(startsAt.getTime() + 90 * 60_000);
  const createRes = await request.post(`${BASE_URL}/api/v1/admin/events`, {
    headers: { Authorization: `Bearer ${adminToken}` },
    data: {
      title: opts.title,
      description: `Automated E2E verification event for ${opts.title}.`,
      starts_at: startsAt.toISOString(),
      ends_at: endsAt.toISOString(),
      timezone: 'Asia/Ho_Chi_Minh',
      location: {
        type: 'in_person',
        venue_name: 'FCAJ E2E Auditorium',
        venue_address: 'District 1, Ho Chi Minh City',
        online_url: null,
      },
      capacity: opts.capacity ?? 5,
      registration_closes_at: null,
      cancellation_deadline: null,
      speaker_applications_enabled: false,
      speaker_application_closes_at: null,
      speaker_materials_closes_at: null,
      max_speakers: null,
    },
  });
  expect(createRes.ok(), `Create event failed: ${createRes.status()}`).toBeTruthy();
  const created = (await createRes.json()) as { id: string };

  const pubRes = await request.post(`${BASE_URL}/api/v1/admin/events/${created.id}/publish`, {
    headers: { Authorization: `Bearer ${adminToken}` },
  });
  expect(pubRes.ok(), `Publish event failed: ${pubRes.status()}`).toBeTruthy();
  return created.id;
}

export async function apiApplyAndApproveMember(
  request: APIRequestContext,
  adminToken: string,
  memberToken: string,
  eventId: string,
): Promise<string> {
  const applyRes = await request.post(`${BASE_URL}/api/v1/events/${eventId}/registrations`, {
    headers: { Authorization: `Bearer ${memberToken}` },
    data: { reason: 'E2E automated route and ticket verification attendance request.' },
  });
  expect(applyRes.ok(), `Apply failed: ${applyRes.status()}`).toBeTruthy();
  const reg = (await applyRes.json()) as { id: string };

  const approveRes = await request.post(
    `${BASE_URL}/api/v1/admin/registrations/${reg.id}/approve`,
    {
      headers: { Authorization: `Bearer ${adminToken}` },
      data: {},
    },
  );
  expect(approveRes.ok(), `Approve failed: ${approveRes.status()}`).toBeTruthy();
  return reg.id;
}

export function uniqueEmail(prefix: string): string {
  const rand = Math.random().toString(36).slice(2, 8);
  return `${prefix}-${Date.now()}-${rand}@example.test`;
}

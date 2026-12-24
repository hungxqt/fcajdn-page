import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import {
  chromium,
  expect,
  test,
  type APIRequestContext,
  type Browser,
  type BrowserContext,
  type BrowserContextOptions,
  type Page,
  type Request,
} from '@playwright/test';
import {
  BASE_URL,
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  apiApplyAndApproveMember,
  apiCreateAndPublishEvent,
  apiLogin,
  apiRegisterAndVerify,
  assertCleanPage,
  assertNoHorizontalOverflow,
  attachCspAndErrorGuards,
  loginViaUi,
  uniqueEmail,
  type ApiSession,
} from './helpers';

// Multi-account Switch, level B (ADR-056): the main browser flows and the E cases of the threat
// model. Each test runs in its own browser context, so each one starts a new account list.
// The spec turns `multi_account_enabled` on through the admin endpoint and restores it afterwards.

interface Member {
  email: string;
  password: string;
  name: string;
  id: string;
}

interface TotpMember extends Member {
  secret: string;
  lastStep: number;
}

const OFFLINE_DB = 'eventhub-offline-check-in-v2';
const SYNC_ROUTE = '**/api/v1/admin/events/*/check-ins/sync';
const GOOGLE_MOCK_PORT = Number(process.env.E2E_GOOGLE_MOCK_OIDC_PORT || '0');

let admin: ApiSession;
let flagWasEnabled = false;
let googleEnabled = false;
let memberA: Member;
let memberB: Member;
let memberC: Member;
let totpAdmin: TotpMember;
let staffS: Member;
let staffS2: Member;
let eventId = '';
let eventTitle = '';
const ticketCodes: string[] = [];
const guestNames = [
  'Nguyễn Gia Bảo',
  'Trần Thị Hoa',
  'Hồ Văn Khoa',
  'Lý Thu Lan',
  'Mai Quốc Việt',
  'Đỗ Thùy Linh',
  'Phan Minh Tâm',
  'Vũ Ngọc Hà',
];

// ---------------------------------------------------------------------------------------------
// Setup helpers
// ---------------------------------------------------------------------------------------------

async function apiJson<T>(
  request: APIRequestContext,
  method: 'GET' | 'POST' | 'PATCH',
  urlPath: string,
  session: ApiSession,
  data?: unknown,
): Promise<{ status: number; body: T }> {
  const res = await request.fetch(`${BASE_URL}${urlPath}`, {
    method,
    headers: { ...session.headers, 'Content-Type': 'application/json' },
    data: data === undefined ? undefined : JSON.stringify(data),
  });
  const text = await res.text();
  return { status: res.status(), body: (text ? JSON.parse(text) : null) as T };
}

async function setMultiAccountFlag(request: APIRequestContext, enabled: boolean): Promise<void> {
  const res = await apiJson<{ enabled: boolean }>(request, 'PATCH', '/api/v1/admin/settings/multi-account', admin, {
    enabled,
  });
  expect(res.status, `PATCH multi-account flag: ${JSON.stringify(res.body)}`).toBe(200);
  expect(res.body.enabled).toBe(enabled);
}

async function registerMember(request: APIRequestContext, prefix: string, name: string): Promise<Member> {
  const created = await apiRegisterAndVerify(request, { email: uniqueEmail(prefix), name });
  const session = await apiLogin(request, created.email, created.password);
  return { ...created, id: session.userId };
}

function base32Decode(input: string): Buffer {
  const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';
  let bits = '';
  for (const char of input.replace(/=+$/, '').toUpperCase()) {
    const index = alphabet.indexOf(char);
    if (index < 0) continue;
    bits += index.toString(2).padStart(5, '0');
  }
  const bytes: number[] = [];
  for (let i = 0; i + 8 <= bits.length; i += 8) bytes.push(parseInt(bits.slice(i, i + 8), 2));
  return Buffer.from(bytes);
}

/** RFC 6238 HMAC-SHA1, 30 s, 6 digits (the server's TOTP parameters). */
function totpAt(secret: string, step: number): string {
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(BigInt(step));
  const digest = crypto.createHmac('sha1', base32Decode(secret)).update(counter).digest();
  const offset = digest[digest.length - 1] & 0x0f;
  const value = (digest.readUInt32BE(offset) & 0x7fffffff) % 1_000_000;
  return value.toString().padStart(6, '0');
}

/** A code the server has not seen yet: steps must strictly increase within the 90 s window. */
async function nextTotpCode(member: { secret: string; lastStep: number }): Promise<string> {
  const now = () => Math.floor(Date.now() / 30_000);
  let step = Math.max(now(), member.lastStep + 1);
  while (step > now() + 1) {
    await new Promise((resolve) => setTimeout(resolve, 1_000));
    step = Math.max(now(), member.lastStep + 1);
  }
  member.lastStep = step;
  return totpAt(member.secret, step);
}

async function enableTotp(
  request: APIRequestContext,
  session: ApiSession,
  password: string,
): Promise<{ secret: string; lastStep: number }> {
  const setup = await apiJson<{ secret_base32: string }>(request, 'POST', '/api/v1/me/mfa/totp/setup', session, {
    current_password: password,
  });
  expect(setup.status, `TOTP setup: ${JSON.stringify(setup.body)}`).toBe(200);
  const member = { secret: setup.body.secret_base32, lastStep: -1 };
  const enabled = await apiJson(request, 'POST', '/api/v1/me/mfa/totp/enable', session, {
    code: await nextTotpCode(member),
  });
  expect(enabled.status, `TOTP enable: ${JSON.stringify(enabled.body)}`).toBe(200);
  return member;
}

// ---------------------------------------------------------------------------------------------
// Browser helpers
// ---------------------------------------------------------------------------------------------

function contextOptions(extra: BrowserContextOptions = {}): BrowserContextOptions {
  const use = test.info().project.use;
  return {
    baseURL: BASE_URL,
    locale: 'vi-VN',
    colorScheme: use.colorScheme ?? 'light',
    viewport: { width: 1440, height: 900 },
    ...extra,
  };
}

function projectTheme(): 'light' | 'ink' {
  return test.info().project.use.colorScheme === 'dark' ? 'ink' : 'light';
}

async function newContext(browser: Browser, extra: BrowserContextOptions = {}): Promise<BrowserContext> {
  return browser.newContext(contextOptions(extra));
}

async function newPage(context: BrowserContext): Promise<Page> {
  const page = await context.newPage();
  await attachCspAndErrorGuards(page);
  return page;
}

/**
 * Replaces `BroadcastChannel` with a channel that delivers nothing, so the tab learns about
 * other tabs only from the server. Posted messages are reported to `posts`.
 */
async function silenceBroadcasts(page: Page, posts: unknown[] = []): Promise<unknown[]> {
  await page.exposeFunction('__reportBroadcast', (message: unknown) => {
    posts.push(message);
  });
  await page.addInitScript(() => {
    class SilentChannel extends EventTarget {
      readonly name: string;
      onmessage: ((event: MessageEvent) => void) | null = null;
      onmessageerror: ((event: MessageEvent) => void) | null = null;
      constructor(name: string) {
        super();
        this.name = name;
      }
      postMessage(message: unknown) {
        void (window as unknown as { __reportBroadcast: (m: unknown) => Promise<void> }).__reportBroadcast({
          channel: this.name,
          message,
        });
      }
      close() {}
    }
    Object.defineProperty(window, 'BroadcastChannel', { value: SilentChannel, configurable: true, writable: true });
  });
  return posts;
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

async function openMenu(page: Page) {
  await page.getByRole('button', { name: 'Open account menu' }).click();
  const menu = page.getByRole('menu');
  await expect(menu).toBeVisible();
  return menu;
}

async function closeMenu(page: Page) {
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toHaveCount(0);
}

/** Marks the current document, so `waitForNewDocument` can tell that a same-URL reload happened. */
async function markDocument(page: Page) {
  await page.evaluate(() => {
    (window as unknown as { __maMarked?: boolean }).__maMarked = true;
  });
}

const REALTIME_CONFIG_ROUTE = (url: URL) => url.pathname === '/api/v1/config/realtime';

/**
 * A switch ends the departing session's event streams (`InvalidateSession`), and the stream's
 * error handler then fetches the realtime config, so a stale tab normally hears the 409 on its own
 * within a moment. Tests of a tab that has not heard yet hold that request, as on a slow connection.
 */
async function holdStreamRecovery(page: Page) {
  await page.route(REALTIME_CONFIG_ROUTE, () => undefined);
}

async function releaseStreamRecovery(page: Page) {
  await page.unroute(REALTIME_CONFIG_ROUTE);
}

async function isMarkedDocument(page: Page): Promise<boolean> {
  return page.evaluate(() => (window as unknown as { __maMarked?: boolean }).__maMarked === true);
}

async function waitForNewDocument(page: Page) {
  await page.waitForFunction(
    () => !(window as unknown as { __maMarked?: boolean }).__maMarked && document.readyState === 'complete',
    null,
    { timeout: 30_000 },
  );
}

/** The account the browser's cookie holds, as the server sees it. */
async function activeEmail(page: Page): Promise<string | null> {
  const res = await page.request.get('/api/v1/auth/bootstrap');
  const body = (await res.json()) as { authenticated?: boolean; user?: { email?: string } | null };
  return body.authenticated ? (body.user?.email ?? null) : null;
}

async function expectSignedInAs(page: Page, member: Member) {
  await expect(page.getByRole('button', { name: 'Open account menu' })).toBeVisible();
  await expect.poll(() => activeEmail(page)).toBe(member.email);
  const menu = await openMenu(page);
  await expect(menu.locator('[data-slot="dropdown-menu-label"]').first()).toContainText(member.email);
  await closeMenu(page);
}

async function fillAddForm(page: Page, email: string, password: string) {
  await page.getByLabel('Email').fill(email);
  await page.getByLabel('Password').fill(password);
  await page.getByRole('button', { name: 'Sign in', exact: true }).click();
}

async function openAddAccount(page: Page) {
  const menu = await openMenu(page);
  await menu.getByRole('menuitem', { name: 'Add another account' }).click();
  await page.waitForURL(/\/accounts\/add/);
  await expect(page.getByRole('heading', { name: 'Add another account' })).toBeVisible();
}

/** Add another account by password; the tab reloads as the new account. */
async function addByPassword(page: Page, member: Member) {
  await openAddAccount(page);
  await markDocument(page);
  await fillAddForm(page, member.email, member.password);
  await waitForNewDocument(page);
  await expect.poll(() => activeEmail(page)).toBe(member.email);
}

/**
 * Switch through the account menu to a ready member; the tab reloads as that member. When the
 * active account has check-ins waiting to sync, the guard's "Switch and keep them" is chosen.
 */
async function switchTo(page: Page, member: Member, opts: { keepPending?: boolean } = {}) {
  await markDocument(page);
  const menu = await openMenu(page);
  await menu.getByRole('menuitem', { name: new RegExp(escapeRegExp(member.name)) }).click();
  if (opts.keepPending) {
    const guard = page.getByRole('dialog', { name: /check-ins? waiting to sync/ });
    await guard.getByRole('button', { name: 'Switch and keep them' }).click();
  }
  await waitForNewDocument(page);
  await expect.poll(() => activeEmail(page)).toBe(member.email);
}

/** Records, in the current document, whether any of `needles` is in the DOM while `when` holds. */
async function watchDom(page: Page, label: string, needles: string[], when: 'overlay' | 'reloading' | 'always') {
  const seen: Array<{ label: string; needle: string; overlay: string | null }> = [];
  const name = `__maDomWatch_${label.replace(/\W/g, '_')}`;
  await page.exposeFunction(name, (needle: string, overlay: string | null) => {
    seen.push({ label, needle, overlay });
  });
  await page.evaluate(
    ({ fn, words, mode }) => {
      const report = (window as unknown as Record<string, (n: string, o: string | null) => void>)[fn];
      const check = () => {
        const overlay = document.querySelector('dialog[data-slot="account-transition-overlay"]');
        const status = overlay?.querySelector('[role="status"]')?.textContent ?? null;
        const applies =
          mode === 'always' ||
          (mode === 'overlay' && overlay !== null) ||
          (mode === 'reloading' && overlay !== null && (status ?? '').startsWith('Loading'));
        if (!applies) return;
        // `always`: what the page renders, not the overlay that names the new account.
        let text = document.body.textContent ?? '';
        if (mode === 'always' && overlay) text = text.replace(overlay.textContent ?? '', '');
        for (const word of words) if (text.includes(word)) report(word, overlay?.textContent ?? null);
      };
      new MutationObserver(check).observe(document.documentElement, {
        childList: true,
        subtree: true,
        characterData: true,
        attributes: true,
      });
      check();
    },
    { fn: name, words: needles, mode: when },
  );
  return seen;
}

// ---------------------------------------------------------------------------------------------
// Offline check-in helpers (real IndexedDB, Web Crypto and the real sync endpoint)
// ---------------------------------------------------------------------------------------------

interface StoreDump {
  pending: Array<{ key: string; ownerPid: string; eventId: string; syncClosesAt: string; fields: string[] }>;
  rosters: Array<{ key: string; ownerPid: string }>;
  quarantine: number;
}

async function readOfflineStore(page: Page): Promise<StoreDump | null> {
  return page.evaluate(async (dbName) => {
    const names = (await indexedDB.databases()).map((db) => db.name);
    if (!names.includes(dbName)) return null;
    const db = await new Promise<IDBDatabase>((resolve, reject) => {
      const req = indexedDB.open(dbName);
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
    });
    const dump = (store: string) =>
      new Promise<Array<{ key: string; value: Record<string, unknown> }>>((resolve, reject) => {
        if (!db.objectStoreNames.contains(store)) {
          resolve([]);
          return;
        }
        const tx = db.transaction(store, 'readonly');
        const keys = tx.objectStore(store).getAllKeys();
        const values = tx.objectStore(store).getAll();
        tx.oncomplete = () =>
          resolve(keys.result.map((key, index) => ({ key: String(key), value: values.result[index] as Record<string, unknown> })));
        tx.onerror = () => reject(tx.error);
      });
    const [pending, rosters, quarantine] = [await dump('pending'), await dump('rosters'), await dump('quarantine')];
    db.close();
    return {
      pending: pending.map((entry) => ({
        key: entry.key,
        ownerPid: String(entry.value.ownerPid),
        eventId: String(entry.value.eventId),
        syncClosesAt: String(entry.value.syncClosesAt),
        fields: Object.keys(entry.value).sort(),
      })),
      rosters: rosters.map((entry) => ({ key: entry.key, ownerPid: String(entry.value.ownerPid) })),
      quarantine: quarantine.length,
    };
  }, OFFLINE_DB);
}

function pendingOf(dump: StoreDump | null, owner: Member) {
  return (dump?.pending ?? []).filter((entry) => entry.ownerPid === owner.id);
}

function rostersOf(dump: StoreDump | null, owner: Member) {
  return (dump?.rosters ?? []).filter((entry) => entry.ownerPid === owner.id);
}

/** Decrypts the owner's pending records with the owner's key, as the app does (MA-T13-18). */
async function decryptPending(page: Page, owner: Member): Promise<Array<Record<string, unknown>>> {
  return page.evaluate(
    async ({ dbName, ownerPid }) => {
      const db = await new Promise<IDBDatabase>((resolve, reject) => {
        const req = indexedDB.open(dbName);
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error);
      });
      const read = <T,>(store: string, key?: string) =>
        new Promise<T>((resolve, reject) => {
          const tx = db.transaction(store, 'readonly');
          const req = key === undefined ? tx.objectStore(store).getAll() : tx.objectStore(store).get(key);
          tx.oncomplete = () => resolve(req.result as T);
          tx.onerror = () => reject(tx.error);
        });
      const stored = await read<{ key: CryptoKey }>('keys', `pending:${ownerPid}`);
      const records = await read<Array<Record<string, unknown>>>('pending');
      db.close();
      const out: Array<Record<string, unknown>> = [];
      for (const record of records.filter((r) => r.ownerPid === ownerPid)) {
        const aad = `eventhub:offline-checkin:v2:pending:${ownerPid}:${String(record.eventId)}:${String(record.entryId)}:${String(record.syncClosesAt)}`;
        const plain = await crypto.subtle.decrypt(
          { name: 'AES-GCM', iv: new Uint8Array(record.iv as Uint8Array), additionalData: new TextEncoder().encode(aad) },
          stored.key,
          record.ciphertext as ArrayBuffer,
        );
        out.push(JSON.parse(new TextDecoder().decode(plain)) as Record<string, unknown>);
      }
      return out;
    },
    { dbName: OFFLINE_DB, ownerPid: owner.id },
  );
}

async function openDesk(page: Page) {
  await page.goto(`/admin/check-in?event=${eventId}`);
  await page.getByRole('button', { name: 'Download offline pack' }).click();
  await expect(page.getByRole('button', { name: 'Refresh offline pack' })).toBeVisible();
}

async function manualCheckIn(page: Page, code: string) {
  const input = page.locator('#manual-ticket-id');
  if (!(await input.isVisible())) {
    await page.getByRole('button', { name: 'Switch to manual entry' }).first().click();
  }
  await expect(input).toBeVisible();
  await input.fill(code);
  await page.locator('form', { has: input }).locator('button[type="submit"]').click();
}

async function scanOffline(page: Page, code: string) {
  await manualCheckIn(page, code);
  await expect(page.getByText(/^Queued offline/).first()).toBeVisible();
  await page.getByRole('button', { name: 'Scan next code' }).click();
  await expect(page.locator('#manual-ticket-id')).toBeVisible();
}

/** The sync endpoint answers `check_in_unavailable`, which keeps the records (A1). */
async function holdSync(target: Page | BrowserContext, calls: Request[] = []): Promise<Request[]> {
  await target.route(SYNC_ROUTE, (route) => {
    calls.push(route.request());
    return route.fulfill({
      status: 409,
      contentType: 'application/json',
      body: JSON.stringify({ error: 'check_in_unavailable', description: 'Check-in is unavailable for this event.' }),
    });
  });
  return calls;
}

const pendingNotice = (count: number) =>
  new RegExp(`^${count} check-ins? recorded offline (is|are) waiting to sync \\(until `);

// ---------------------------------------------------------------------------------------------
// Google mock identity provider (gated like google-oidc.spec.ts)
// ---------------------------------------------------------------------------------------------

interface GoogleIdentity {
  email: string;
  sub: string;
  name: string;
}

interface GoogleMock {
  next: GoogleIdentity | null;
  close: () => Promise<void>;
}

function startGoogleMock(port: number): Promise<GoogleMock> {
  const { publicKey, privateKey } = crypto.generateKeyPairSync('rsa', { modulusLength: 2048 });
  const jwk = publicKey.export({ format: 'jwk' }) as { n: string; e: string };
  // A kid of its own: google-oidc.spec.ts signs with `e2e-k1` and another key.
  const kid = `e2e-ma-${crypto.randomBytes(4).toString('hex')}`;
  const issuer = `http://127.0.0.1:${port}`;
  const codes = new Map<string, { challenge: string; redirectUri: string; nonce: string; identity: GoogleIdentity }>();
  const mock: GoogleMock = { next: null, close: async () => undefined };
  const json = (res: http.ServerResponse, status: number, body: unknown) => {
    res.writeHead(status, { 'Content-Type': 'application/json', 'Cache-Control': 'max-age=0' });
    res.end(JSON.stringify(body));
  };
  const server = http.createServer((req, res) => {
    const url = new URL(req.url ?? '/', issuer);
    if (req.method === 'GET' && url.pathname === '/.well-known/openid-configuration') {
      json(res, 200, {
        issuer,
        authorization_endpoint: `${issuer}/authorize`,
        token_endpoint: `${issuer}/token`,
        jwks_uri: `${issuer}/jwks`,
        response_types_supported: ['code'],
        subject_types_supported: ['public'],
        id_token_signing_alg_values_supported: ['RS256'],
      });
      return;
    }
    if (req.method === 'GET' && url.pathname === '/jwks') {
      json(res, 200, { keys: [{ kty: 'RSA', use: 'sig', alg: 'RS256', kid, n: jwk.n, e: jwk.e }] });
      return;
    }
    if (req.method === 'GET' && url.pathname === '/authorize') {
      const identity = mock.next;
      if (!identity) {
        res.writeHead(500).end('no identity queued');
        return;
      }
      const code = `e2e-ma-${crypto.randomBytes(12).toString('hex')}`;
      const redirectUri = url.searchParams.get('redirect_uri') ?? '';
      codes.set(code, {
        challenge: url.searchParams.get('code_challenge') ?? '',
        redirectUri,
        nonce: url.searchParams.get('nonce') ?? '',
        identity,
      });
      const target = new URL(redirectUri);
      target.searchParams.set('code', code);
      target.searchParams.set('state', url.searchParams.get('state') ?? '');
      res.writeHead(302, { Location: target.toString() });
      res.end();
      return;
    }
    if (req.method === 'POST' && url.pathname === '/token') {
      const chunks: Buffer[] = [];
      req.on('data', (chunk: Buffer) => chunks.push(chunk));
      req.on('end', () => {
        const body = new URLSearchParams(Buffer.concat(chunks).toString('utf8'));
        const entry = codes.get(body.get('code') ?? '');
        codes.delete(body.get('code') ?? '');
        const verifier = body.get('code_verifier') ?? '';
        const challenge = crypto.createHash('sha256').update(verifier).digest().toString('base64url');
        if (!entry || entry.redirectUri !== body.get('redirect_uri') || challenge !== entry.challenge) {
          json(res, 400, { error: 'invalid_grant' });
          return;
        }
        const now = Math.floor(Date.now() / 1000);
        const header = Buffer.from(JSON.stringify({ alg: 'RS256', typ: 'JWT', kid })).toString('base64url');
        const claims = Buffer.from(
          JSON.stringify({
            iss: issuer,
            sub: entry.identity.sub,
            aud: 'test-google-client-id',
            nonce: entry.nonce,
            email: entry.identity.email,
            email_verified: true,
            name: entry.identity.name,
            iat: now,
            exp: now + 600,
            auth_time: now,
          }),
        ).toString('base64url');
        const signature = crypto.sign('RSA-SHA256', Buffer.from(`${header}.${claims}`), privateKey).toString('base64url');
        json(res, 200, {
          access_token: 'e2e-ma-access-token',
          token_type: 'Bearer',
          expires_in: 3600,
          id_token: `${header}.${claims}.${signature}`,
        });
      });
      return;
    }
    res.writeHead(404).end();
  });
  return new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(port, '127.0.0.1', () => {
      mock.close = () => new Promise((done) => server.close(() => done()));
      resolve(mock);
    });
  });
}

let googleMock: GoogleMock | null = null;

function googleIdentity(prefix: string, name: string): GoogleIdentity {
  const tag = `${Date.now()}-${crypto.randomBytes(3).toString('hex')}`;
  return { email: `e2e-ma-${prefix}-${tag}@gmail.com`, sub: `e2e-ma-${prefix}-sub-${tag}`, name };
}

/** Signs a new Google user up in its own context and returns it with that context's page. */
async function googleSignUp(browser: Browser, identity: GoogleIdentity) {
  const context = await newContext(browser);
  const page = await newPage(context);
  googleMock!.next = identity;
  await page.goto('/login');
  await page.getByRole('button', { name: 'Continue with Google' }).click();
  await page.waitForURL((url) => url.origin === new URL(BASE_URL).origin && url.pathname === '/events');
  await expect.poll(() => activeEmail(page)).toBe(identity.email);
  return { context, page };
}

// ---------------------------------------------------------------------------------------------

test.describe('Multi-account switch', () => {
  test.describe.configure({ timeout: 180_000 });

  test.beforeAll(async ({ request }, testInfo) => {
    testInfo.setTimeout(240_000);
    admin = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const current = await apiJson<{ enabled: boolean }>(request, 'GET', '/api/v1/admin/settings/multi-account', admin);
    expect(current.status).toBe(200);
    flagWasEnabled = current.body.enabled;
    await setMultiAccountFlag(request, true);
    const boot = (await (await fetch(`${BASE_URL}/api/v1/auth/bootstrap`)).json()) as { google_oauth_enabled?: boolean };
    googleEnabled = Boolean(boot.google_oauth_enabled) && GOOGLE_MOCK_PORT > 0;
    if (googleEnabled) googleMock = await startGoogleMock(GOOGLE_MOCK_PORT);

    const theme = projectTheme();
    memberA = await registerMember(request, `ma-a-${theme}`, 'Nguyễn Văn An');
    memberB = await registerMember(request, `ma-b-${theme}`, 'Trần Thị Bình');
    memberC = await registerMember(request, `ma-c-${theme}`, 'Lê Minh Châu');

    // An admin with TOTP: promoted by the seeded admin, then enrolled.
    const adminUser = await registerMember(request, `ma-adm-${theme}`, 'Phạm Quản Trị');
    const promoted = await apiJson(request, 'PATCH', `/api/v1/admin/users/${adminUser.id}/role`, admin, { role: 'admin' });
    expect(promoted.status, `promote: ${JSON.stringify(promoted.body)}`).toBe(200);
    const adminSession = await apiLogin(request, adminUser.email, adminUser.password);
    totpAdmin = { ...adminUser, ...(await enableTotp(request, adminSession, adminUser.password)) };

    // An event whose check-in window is open, two staff accounts and three tickets.
    eventTitle = `Multi-account ${theme} ${Date.now().toString(36)}`;
    eventId = await apiCreateAndPublishEvent(request, admin, { title: eventTitle, startsInMinutes: 30, capacity: 30 });
    staffS = await registerMember(request, `ma-s-${theme}`, 'Võ Thị Soát');
    staffS2 = await registerMember(request, `ma-s2-${theme}`, 'Đặng Văn Hai');
    for (const [member, role] of [
      [staffS, 'co_organizer'],
      [staffS2, 'check_in_staff'],
    ] as const) {
      const assigned = await apiJson(request, 'POST', `/api/v1/admin/events/${eventId}/staff`, admin, {
        email: member.email,
        staff_role: role,
      });
      expect(assigned.status, `assign ${role}: ${JSON.stringify(assigned.body)}`).toBeLessThan(300);
    }
    // One ticket per offline scan in this file; a ticket synced once is never scanned again.
    ticketCodes.length = 0;
    for (const [index, name] of guestNames.entries()) {
      const guest = await apiRegisterAndVerify(request, { email: uniqueEmail(`ma-g${index}-${theme}`), name });
      const guestSession = await apiLogin(request, guest.email, guest.password);
      const registration = await apiApplyAndApproveMember(request, admin, guestSession, eventId);
      const ticket = await request.get(`${BASE_URL}/api/v1/me/participations/${registration}/ticket`, {
        headers: { Cookie: guestSession.cookieHeader },
      });
      expect(ticket.status()).toBe(200);
      ticketCodes.push(((await ticket.json()) as { ticket_id: string }).ticket_id);
    }
  });

  test.afterAll(async ({ request }) => {
    await googleMock?.close();
    googleMock = null;
    if (admin && !flagWasEnabled) await setMultiAccountFlag(request, false);
  });

  // -------------------------------------------------------------------------------------------
  // Adding accounts
  // -------------------------------------------------------------------------------------------

  test('add a second account by password and switch between ordinary accounts without re-auth', async ({ browser }) => {
    const context = await newContext(browser);
    const page = await newPage(context);
    await loginViaUi(page, memberA.email, memberA.password);
    await page.goto('/events');
    await openAddAccount(page);
    await expect(page.getByText(`You stay signed in as ${memberA.name}`)).toBeVisible();
    await expect(page.locator('html')).toHaveAttribute('data-theme', projectTheme());
    await markDocument(page);
    await fillAddForm(page, memberB.email, memberB.password);
    await waitForNewDocument(page);
    await expect(page).toHaveURL(/\/events$/);
    await expectSignedInAs(page, memberB);

    const menu = await openMenu(page);
    await expect(menu.getByRole('group', { name: 'Other accounts on this browser' })).toContainText(memberA.name);
    await closeMenu(page);

    // Ordinary accounts switch at once, both ways, without a password prompt.
    for (const target of [memberA, memberB, memberA]) {
      await switchTo(page, target);
      await expect(page.getByRole('dialog', { name: "Verify it's you" })).toHaveCount(0);
    }
    await expectSignedInAs(page, memberA);
    await assertCleanPage(page, 'password add and switch');
    await context.close();
  });

  test('add an admin by password and TOTP, then re-authenticate into it at step-up strength', async ({ browser }) => {
    const context = await newContext(browser);
    const page = await newPage(context);
    await loginViaUi(page, memberA.email, memberA.password);
    await page.goto('/events');
    await openAddAccount(page);
    await page.getByLabel('Email').fill(totpAdmin.email);
    await page.getByLabel('Password').fill(totpAdmin.password);
    await page.getByRole('button', { name: 'Sign in', exact: true }).click();
    await expect(page.getByRole('heading', { name: 'Two-factor authentication (2FA)' })).toBeVisible();
    await markDocument(page);
    await page.getByLabel('6-digit verification code').fill(await nextTotpCode(totpAdmin));
    await page.getByRole('button', { name: 'Verify and sign in' }).click();
    await waitForNewDocument(page);
    await expectSignedInAs(page, totpAdmin);

    // Switching away from a privileged account ends its session here: it needs "Verify it's you".
    await switchTo(page, memberA);
    let menu = await openMenu(page);
    const adminItem = menu.getByRole('menuitem', { name: new RegExp(escapeRegExp(totpAdmin.name)) });
    await expect(adminItem).toContainText("Verify it's you");
    await adminItem.click();
    const verify = page.getByRole('dialog', { name: "Verify it's you" });
    await expect(verify).toBeVisible();
    await expect(verify.getByLabel('Email')).toHaveValue(totpAdmin.email);
    await verify.getByLabel('Password').fill(totpAdmin.password);
    await verify.getByRole('button', { name: 'Continue', exact: true }).click();
    await expect(verify.getByLabel('6-digit verification code')).toBeVisible();
    await markDocument(page);
    await verify.getByLabel('6-digit verification code').fill(await nextTotpCode(totpAdmin));
    await verify.getByRole('button', { name: 'Verify and sign in' }).click();
    await waitForNewDocument(page);
    await expectSignedInAs(page, totpAdmin);

    // The switch endpoint itself refuses a privileged target (403 account_reauth_required).
    await switchTo(page, memberA);
    menu = await openMenu(page);
    await expect(menu.getByRole('menuitem', { name: new RegExp(escapeRegExp(totpAdmin.name)) })).toContainText(
      "Verify it's you",
    );
    await closeMenu(page);
    await assertCleanPage(page, 'TOTP admin add and re-auth');
    await context.close();
  });

  test('add a second account by passkey (CDP virtual authenticator)', async ({ browser, request }) => {
    // WebAuthn needs a domain as RP ID ("localhost"), not an IP address.
    const localBase = BASE_URL.replace('127.0.0.1', 'localhost');
    const passkeyUser = await registerMember(request, `ma-pk-${projectTheme()}`, 'Bùi Khóa Mật');
    const context = await newContext(browser, { baseURL: localBase });
    const page = await newPage(context);
    const cdp = await context.newCDPSession(page);
    await cdp.send('WebAuthn.enable');
    const { authenticatorId } = await cdp.send('WebAuthn.addVirtualAuthenticator', {
      options: {
        protocol: 'ctap2',
        transport: 'internal',
        hasResidentKey: true,
        hasUserVerification: true,
        isUserVerified: true,
        automaticPresenceSimulation: true,
      },
    });
    // While off, the sign-in page's passkey autofill cannot pick the passkey on its own.
    const presence = (enabled: boolean) =>
      cdp.send('WebAuthn.setAutomaticPresenceSimulation', { authenticatorId, enabled });

    // The passkey user registers a passkey (password step-up), then signs out.
    await loginViaUi(page, passkeyUser.email, passkeyUser.password);
    await page.goto('/me/profile/security');
    await page.getByRole('button', { name: 'Add passkey' }).click();
    await page.getByRole('button', { name: 'Create passkey' }).click();
    await expect(page.getByRole('heading', { name: 'Verify your identity' })).toBeVisible();
    await page.locator('#step-up-current-password').fill(passkeyUser.password);
    await page.getByRole('button', { name: 'Confirm password' }).click();
    await expect(page.getByText('Passkey registered.')).toBeVisible();
    let menu = await openMenu(page);
    await menu.getByRole('menuitem', { name: 'Sign out', exact: true }).click();
    await page.waitForURL(/\/events$/);
    await expect.poll(() => activeEmail(page)).toBeNull();

    // A signs in, then adds the passkey account.
    await presence(false);
    await loginViaUi(page, memberA.email, memberA.password);
    await page.goto('/events');
    await openAddAccount(page);
    await presence(true);
    await markDocument(page);
    await page.getByRole('button', { name: 'Sign in with passkey' }).click();
    await waitForNewDocument(page);
    await expectSignedInAs(page, passkeyUser);
    menu = await openMenu(page);
    await expect(menu.getByRole('group', { name: 'Other accounts on this browser' })).toContainText(memberA.name);
    await closeMenu(page);
    await switchTo(page, memberA);
    await assertCleanPage(page, 'passkey add');
    await context.close();
  });

  test('add a second account by Google', async ({ browser }) => {
    test.skip(!googleEnabled, 'needs GOOGLE_OAUTH_ENABLED with the mock IdP (set E2E_GOOGLE_MOCK_OIDC_PORT)');
    const identity = googleIdentity('g', 'Google Thành Viên');
    const signUp = await googleSignUp(browser, identity);
    await signUp.context.close();

    const context = await newContext(browser);
    const page = await newPage(context);
    await loginViaUi(page, memberA.email, memberA.password);
    await page.goto('/events');
    await openAddAccount(page);
    googleMock!.next = identity;
    await page.getByRole('button', { name: 'Continue with Google' }).click();
    await page.waitForURL((url) => url.origin === new URL(BASE_URL).origin && url.pathname === '/events');
    await expect.poll(() => activeEmail(page)).toBe(identity.email);
    const menu = await openMenu(page);
    await expect(menu.getByRole('group', { name: 'Other accounts on this browser' })).toContainText(memberA.name);
    await closeMenu(page);
    await switchTo(page, memberA);
    await assertCleanPage(page, 'Google add');
    await context.close();
  });

  test('MA-T9-06 adding an MFA-enabled Google account lands on the second-factor step and keeps A', async ({
    browser,
  }) => {
    test.skip(!googleEnabled, 'needs GOOGLE_OAUTH_ENABLED with the mock IdP (set E2E_GOOGLE_MOCK_OIDC_PORT)');
    const identity = googleIdentity('gmfa', 'Google Hai Lớp');
    const signUp = await googleSignUp(browser, identity);
    // Passwordless account: TOTP enrolment needs a fresh Google step-up first.
    const origin = new URL(BASE_URL).origin;
    const boot = (await (await signUp.page.request.get('/api/v1/auth/bootstrap')).json()) as { csrf_token: string };
    const headers = { Origin: origin, 'X-CSRF-Token': boot.csrf_token, 'Content-Type': 'application/json' };
    const stepUp = await signUp.page.request.post('/api/v1/me/step-up/google/start', {
      headers,
      data: { action: 'totp_setup' },
    });
    expect(stepUp.status(), await stepUp.text()).toBe(200);
    googleMock!.next = identity;
    await signUp.page.goto(((await stepUp.json()) as { authorize_url: string }).authorize_url);
    await signUp.page.waitForURL((url) => url.origin === origin);
    const setup = await signUp.page.request.post('/api/v1/me/mfa/totp/setup', { headers, data: {} });
    expect(setup.status(), await setup.text()).toBe(200);
    const totp = { secret: ((await setup.json()) as { secret_base32: string }).secret_base32, lastStep: -1 };
    const enable = await signUp.page.request.post('/api/v1/me/mfa/totp/enable', {
      headers,
      data: { code: await nextTotpCode(totp) },
    });
    expect(enable.status(), await enable.text()).toBe(200);
    await signUp.context.close();

    const context = await newContext(browser);
    const page = await newPage(context);
    await loginViaUi(page, memberA.email, memberA.password);
    await page.goto('/events');
    await openAddAccount(page);
    googleMock!.next = identity;
    await page.getByRole('button', { name: 'Continue with Google' }).click();
    await expect(page.getByRole('heading', { name: 'Two-factor authentication (2FA)' })).toBeVisible();
    await expect(page).toHaveURL(/\/accounts\/add\?next=/);
    // A's session cookie stays while the second factor is pending.
    await expect.poll(() => activeEmail(page)).toBe(memberA.email);
    await markDocument(page);
    await page.getByLabel('6-digit verification code').fill(await nextTotpCode(totp));
    await page.getByRole('button', { name: 'Verify and sign in' }).click();
    await waitForNewDocument(page);
    await expect.poll(() => activeEmail(page)).toBe(identity.email);
    const menu = await openMenu(page);
    await expect(menu.getByRole('group', { name: 'Other accounts on this browser' })).toContainText(memberA.name);
    await closeMenu(page);
    await assertCleanPage(page, 'MFA Google add');
    await context.close();
  });

  // -------------------------------------------------------------------------------------------
  // Sign-out, chooser, regroup, mobile
  // -------------------------------------------------------------------------------------------

  test('MA-T4-09 Sign out shows the chooser without that account; Sign out of all accounts on this browser', async ({
    browser,
  }) => {
    const context = await newContext(browser);
    const page = await newPage(context);
    await loginViaUi(page, memberA.email, memberA.password);
    await page.goto('/events');
    await addByPassword(page, memberB);
    await addByPassword(page, memberC);
    await switchTo(page, memberA);

    let menu = await openMenu(page);
    await menu.getByRole('menuitem', { name: 'Sign out', exact: true }).click();
    await page.waitForURL(/\/accounts\/choose\?next=%2Fevents$/);
    const choices = page.getByRole('list', { name: 'Accounts on this browser' });
    await expect(choices.getByRole('listitem')).toHaveCount(2);
    await expect(choices).toContainText(memberB.name);
    await expect(choices).toContainText(memberC.name);
    await expect(choices).not.toContainText(memberA.name);
    await expect.poll(() => activeEmail(page)).toBeNull();
    await markDocument(page);
    await choices.getByRole('button', { name: new RegExp(escapeRegExp(memberC.name)) }).click();
    await waitForNewDocument(page);
    await expect(page).toHaveURL(/\/events$/);
    await expectSignedInAs(page, memberC);

    menu = await openMenu(page);
    await menu.getByRole('menuitem', { name: 'Sign out of all accounts on this browser' }).click();
    await page.waitForURL(/\/events$/);
    await expect.poll(() => activeEmail(page)).toBeNull();
    await expect(page.getByRole('button', { name: 'Open account menu' })).toHaveCount(0);
    const groupCookie = (await context.cookies()).find((cookie) => cookie.name.includes('session_group'));
    expect(groupCookie, 'the group cookie is cleared').toBeUndefined();
    await page.goto('/accounts/choose');
    await page.waitForURL(/\/login/);
    await assertCleanPage(page, 'chooser and sign out of all');
    await context.close();
  });

  test('a lost addition response leads to the out-of-sync notice and Regroup', async ({ browser }) => {
    const context = await newContext(browser);
    const page = await newPage(context);
    await loginViaUi(page, memberA.email, memberA.password);
    await page.goto('/events');
    await addByPassword(page, memberB);

    // C's addition commits on the server, but its response (with the rotated group token) is lost.
    const before = await context.cookies();
    await page.route('**/api/v1/auth/login', async (route) => {
      await route.fetch();
      await context.clearCookies();
      await context.addCookies(before);
      await route.abort('connectionreset');
    });
    await openAddAccount(page);
    await fillAddForm(page, memberC.email, memberC.password);
    await expect(page.getByText(/Your connection was interrupted/)).toBeVisible();
    await page.unroute('**/api/v1/auth/login');
    await expect.poll(() => activeEmail(page)).toBe(memberB.email);

    await page.goto('/accounts');
    const notice = page.getByText('Your account list on this browser is out of sync');
    await expect(notice).toBeVisible();
    await page.getByRole('button', { name: 'Start a new account list on this browser' }).click();
    await expect(notice).toBeHidden();
    await expect(page.getByRole('list', { name: 'Accounts on this browser' }).getByRole('listitem')).toHaveCount(1);
    await expect.poll(() => activeEmail(page)).toBe(memberB.email);
    await assertCleanPage(page, 'regroup');
    await context.close();
  });

  test('the mobile Sheet at 375 px lists the accounts and switches', async ({ browser }) => {
    const context = await newContext(browser, { viewport: { width: 375, height: 812 }, isMobile: false });
    const page = await newPage(context);
    await loginViaUi(page, memberA.email, memberA.password);
    await page.goto('/events');
    await page.getByRole('button', { name: 'Site menu' }).click();
    let sheet = page.getByRole('dialog', { name: 'Site menu' });
    await sheet.getByRole('link', { name: 'Add another account' }).click();
    await page.waitForURL(/\/accounts\/add/);
    await assertNoHorizontalOverflow(page, 'add account at 375');
    await markDocument(page);
    await fillAddForm(page, memberB.email, memberB.password);
    await waitForNewDocument(page);
    await expect.poll(() => activeEmail(page)).toBe(memberB.email);

    await page.getByRole('button', { name: 'Site menu' }).click();
    sheet = page.getByRole('dialog', { name: 'Site menu' });
    const accounts = sheet.getByRole('region', { name: 'Accounts on this browser' });
    await expect(accounts).toBeVisible();
    await expect(sheet.getByRole('radiogroup', { name: 'Theme' })).toBeVisible();
    await assertNoHorizontalOverflow(page, 'Sheet at 375');
    await markDocument(page);
    await accounts.getByRole('button', { name: new RegExp(escapeRegExp(memberA.name)) }).click();
    await waitForNewDocument(page);
    await expect.poll(() => activeEmail(page)).toBe(memberA.email);

    await page.getByRole('button', { name: 'Site menu' }).click();
    sheet = page.getByRole('dialog', { name: 'Site menu' });
    await expect(sheet.getByRole('region', { name: 'Accounts on this browser' })).toContainText(memberB.name);
    await sheet.getByRole('button', { name: 'Sign out of all accounts on this browser' }).click();
    await expect.poll(() => activeEmail(page)).toBeNull();
    await assertCleanPage(page, 'mobile Sheet');
    await context.close();
  });

  // -------------------------------------------------------------------------------------------
  // Tab identity (T3, T4, T11)
  // -------------------------------------------------------------------------------------------

  test('MA-T3-10 every /api/v1 request carries the account context except bootstrap, csrf and the legacy fallback', async ({
    browser,
  }) => {
    const context = await newContext(browser);
    const page = await newPage(context);
    const missing: string[] = [];
    let checked = 0;
    let bootstrapped = false;
    let beforeBootstrap = 0;
    let publicImages = 0;
    page.on('framenavigated', (frame) => {
      if (frame === page.mainFrame()) bootstrapped = false;
    });
    page.on('requestfinished', (req) => {
      if (new URL(req.url()).pathname === '/api/v1/auth/bootstrap') bootstrapped = true;
    });
    page.on('request', (req) => {
      const url = new URL(req.url());
      if (url.origin !== new URL(BASE_URL).origin || !url.pathname.startsWith('/api/v1/')) return;
      if (req.resourceType() === 'document') return;
      if (url.pathname === '/api/v1/auth/bootstrap' || url.pathname === '/api/v1/auth/csrf') return;
      // An <img> cannot send headers, so header-less subresource GETs are unbound by design (THREAT-MODEL
      // section 7, residual 5). Sponsor logos are anonymous and identical for every viewer (no user extractor,
      // Cache-Control public); the home page loads them lazily once a featured partner has a logo.
      if (req.resourceType() === 'image' && /^\/api\/v1\/sponsors\/[^/]+\/logo\/[^/]+$/.test(url.pathname)) {
        publicImages += 1;
        return;
      }
      // Before the first bootstrap of a document answered, the tab does not know its identity yet
      // (this includes the legacy fallback `/api/v1/me`); such requests carry no context.
      if (!bootstrapped) {
        beforeBootstrap += 1;
        return;
      }
      checked += 1;
      const header = req.headers()['x-account-context'];
      const query = url.searchParams.get('account_context');
      if (!header && !query) missing.push(`${req.method()} ${url.pathname}${url.search} (${req.resourceType()})`);
    });
    await page.goto('/events');
    await loginViaUi(page, memberA.email, memberA.password);
    for (const route of ['/events', '/me/profile', '/me/profile/security', `/events/${eventId}`]) {
      await page.goto(route);
      await page.waitForLoadState('networkidle');
    }
    await addByPassword(page, memberB);
    await page.goto('/accounts');
    await expect(page.getByRole('list', { name: 'Accounts on this browser' }).getByRole('listitem')).toHaveCount(2);
    await switchTo(page, memberA);
    await page.goto('/me/profile/notifications');
    await page.waitForLoadState('networkidle');
    const menu = await openMenu(page);
    await menu.getByRole('menuitem', { name: 'Sign out', exact: true }).click();
    await page.waitForURL(/\/accounts\/choose/);
    await page.waitForLoadState('networkidle');
    expect(checked).toBeGreaterThan(10);
    test.info().annotations.push({ type: 'requests', description: `checked=${checked} before-bootstrap=${beforeBootstrap} public-images=${publicImages}` });
    expect(missing, 'requests without X-Account-Context or ?account_context').toEqual([]);
    await context.close();
  });

  test('MA-T3-11 a tab that missed the switch gets 409, shows the overlay and reloads as B', async ({ browser }) => {
    const context = await newContext(browser);
    const tab2 = await newPage(context);
    await loginViaUi(tab2, memberA.email, memberA.password);
    await tab2.goto('/events');
    await addByPassword(tab2, memberB);
    await switchTo(tab2, memberA);

    const tab1 = await newPage(context);
    await silenceBroadcasts(tab1);
    await tab1.goto('/me/profile');
    await expect(tab1.getByLabel('Full name')).toHaveValue(memberA.name);

    await holdStreamRecovery(tab1);
    await switchTo(tab2, memberB);
    await markDocument(tab1);
    const seen = await watchDom(tab1, 't3-11', [memberA.name, memberA.email], 'overlay');
    const mismatch = tab1.waitForResponse((res) => res.status() === 409 && res.url().includes('/api/v1/'));
    await tab1.getByRole('button', { name: 'Open account menu' }).click();
    const answered = await mismatch;
    expect(((await answered.json()) as { error?: string }).error).toBe('account_context_mismatch');
    await releaseStreamRecovery(tab1);
    await waitForNewDocument(tab1);
    expect(seen, "A's name or email in the DOM while the overlay was shown").toEqual([]);
    await expect(tab1.getByLabel('Full name')).toHaveValue(memberB.name);
    await context.close();
  });

  test('MA-T3-14 a tab that rendered A follows anonymous in place and reloads before rendering B', async ({ browser }) => {
    const context = await newContext(browser);
    const tab1 = await newPage(context);
    await loginViaUi(tab1, memberA.email, memberA.password);
    await tab1.goto('/events');
    await expect(tab1.getByRole('button', { name: 'Open account menu' })).toBeVisible();
    await markDocument(tab1);
    const seenB = await watchDom(tab1, 't3-14', [memberB.name], 'always');

    const tab2 = await newPage(context);
    await tab2.goto('/events');
    const menu = await openMenu(tab2);
    await menu.getByRole('menuitem', { name: 'Sign out', exact: true }).click();
    await expect.poll(() => activeEmail(tab2)).toBeNull();

    // Anonymous: in place (same document), the signed-in chrome is gone.
    await expect(tab1.getByRole('button', { name: 'Open account menu' })).toHaveCount(0);
    expect(await isMarkedDocument(tab1)).toBe(true);

    // A page that never rendered a user updates in place.
    const tab3 = await newPage(context);
    await tab3.goto('/events');
    await expect(tab3.getByRole('link', { name: /sign in/i }).first()).toBeVisible();
    await markDocument(tab3);

    await loginViaUi(tab2, memberB.email, memberB.password);
    await waitForNewDocument(tab1);
    expect(seenB, "B's name rendered in the document that showed A").toEqual([]);
    await expect(tab1.getByRole('button', { name: 'Open account menu' })).toBeVisible();
    await expect(tab3.getByRole('button', { name: 'Open account menu' })).toBeVisible();
    expect(await isMarkedDocument(tab3), 'the page that never rendered a user stays in place').toBe(true);
    await context.close();
  });

  test('MA-T3-15 a stale tab signing out never signs out the account the browser now uses', async ({ browser }) => {
    const context = await newContext(browser);
    const tab2 = await newPage(context);
    await loginViaUi(tab2, memberA.email, memberA.password);
    await tab2.goto('/events');
    await addByPassword(tab2, memberB);
    await switchTo(tab2, memberA);

    const posts: unknown[] = [];
    const tab1 = await newPage(context);
    await silenceBroadcasts(tab1, posts);
    await tab1.goto('/me/profile');
    await expect(tab1.getByLabel('Full name')).toHaveValue(memberA.name);

    // The cookie holds B: Sign out in tab 1 (still showing A) is refused, and tab 1 reloads as B.
    // Opening the menu refreshes the account list, which would tell tab 1 at once; that request is
    // held, as on a slow connection, so the click reaches Sign out first. The stream's recovery
    // request after the switch is held for the same reason (holdStreamRecovery).
    await tab1.route(
      (url) => url.pathname === '/api/v1/auth/accounts',
      () => undefined,
    );
    await holdStreamRecovery(tab1);
    await switchTo(tab2, memberB);
    await markDocument(tab1);
    const logout = tab1.waitForResponse((res) => new URL(res.url()).pathname === '/api/v1/auth/logout');
    let menu = await openMenu(tab1);
    await menu.getByRole('menuitem', { name: 'Sign out', exact: true }).click();
    expect([403, 409]).toContain((await logout).status());
    await releaseStreamRecovery(tab1);
    await waitForNewDocument(tab1);
    await expect.poll(() => activeEmail(tab1)).toBe(memberB.email);
    expect(JSON.stringify(posts), 'no sign-out broadcast').not.toMatch(/signed_out|"logout"/);
    await expect(tab2.getByRole('button', { name: 'Open account menu' })).toBeVisible();
    expect(await activeEmail(tab2)).toBe(memberB.email);

    // The cookie holds nothing: tab 1 (showing B) signs out after tab 2 signed out of everything.
    posts.length = 0;
    await holdStreamRecovery(tab1);
    menu = await openMenu(tab2);
    await menu.getByRole('menuitem', { name: 'Sign out of all accounts on this browser' }).click();
    await expect.poll(() => activeEmail(tab2)).toBeNull();
    menu = await openMenu(tab1);
    await menu.getByRole('menuitem', { name: 'Sign out', exact: true }).click();
    await expect(tab1.getByRole('button', { name: 'Open account menu' })).toHaveCount(0);
    // The server already shows this tab's account signed out, so the tab confirms its own
    // sign-out (ADR 3.9.4); it names only its own account and signs nobody else out.
    const signedOut = posts
      .map((post) => (post as { message?: { type?: string; userId?: string } }).message)
      .filter((message) => message?.type === 'signed_out');
    expect(signedOut.every((message) => message?.userId === memberB.id)).toBe(true);
    expect(await activeEmail(tab1)).toBeNull();
    expect(await activeEmail(tab2)).toBeNull();
    await context.close();
  });

  test('MA-T3-17 a background tab with unsaved changes pauses: Switch back keeps the form, Reload as reloads', async ({
    browser,
  }) => {
    const context = await newContext(browser);
    const page = await newPage(context);
    await loginViaUi(page, memberA.email, memberA.password);
    await page.goto('/events');
    await addByPassword(page, memberB);
    await page.goto('/me/profile');
    const fullName = page.getByLabel('Full name');
    await expect(fullName).toHaveValue(memberB.name);
    await fullName.fill(`${memberB.name} (edited)`);
    const dialogs: string[] = [];
    page.on('dialog', (dialog) => {
      dialogs.push(dialog.type());
      void dialog.dismiss();
    });

    const other = await newPage(context);
    await other.goto('/events');
    await switchTo(other, memberA);
    const paused = page.getByRole('dialog', { name: 'This browser switched to another account' });
    await expect(paused).toBeVisible();
    await expect(paused.getByRole('button', { name: `Reload as ${memberA.name}` })).toBeVisible();
    await paused.getByRole('button', { name: `Switch back to ${memberB.name}` }).click();
    await expect(paused).toBeHidden();
    await expect(fullName).toHaveValue(`${memberB.name} (edited)`);
    await expect.poll(() => activeEmail(page)).toBe(memberB.email);

    await other.reload();
    await switchTo(other, memberA);
    await expect(paused).toBeVisible();
    await markDocument(page);
    await paused.getByRole('button', { name: `Reload as ${memberA.name}` }).click();
    await waitForNewDocument(page);
    await expect(page.getByLabel('Full name')).toHaveValue(memberA.name);
    expect(dialogs, 'no beforeunload prompt').toEqual([]);
    await context.close();
  });

  test('MA-T4-04 switching from /me/registrations shows none of A once the overlay appears', async ({ browser, request }) => {
    const aSession = await apiLogin(request, memberA.email, memberA.password);
    const registered = await request.post(`${BASE_URL}/api/v1/events/${eventId}/registrations`, {
      headers: aSession.headers,
      data: { reason: 'E2E multi-account registration list isolation check.' },
    });
    expect([200, 201, 409]).toContain(registered.status());

    const context = await newContext(browser);
    const page = await newPage(context);
    await loginViaUi(page, memberB.email, memberB.password);
    await page.goto('/events');
    await addByPassword(page, memberA);
    await page.goto('/me/registrations');
    await expect(page.getByText(eventTitle).first()).toBeVisible();
    const seen = await watchDom(page, 't4-04', [memberA.name, eventTitle], 'reloading');
    await switchTo(page, memberB);
    expect(seen, "A's name or registrations in the DOM after the overlay appeared").toEqual([]);
    await page.waitForLoadState('networkidle');
    await expect(page.getByText(eventTitle)).toHaveCount(0);
    await context.close();
  });

  test('MA-T11-05 web storage, IndexedDB and document.cookie hold no token and no account list', async ({ browser }) => {
    const context = await newContext(browser);
    const page = await newPage(context);
    const secrets = new Set<string>();
    const collect = async () => {
      for (const cookie of await context.cookies()) {
        if (/session|csrf|mfa|step_up/i.test(cookie.name) && cookie.value.length >= 16) secrets.add(cookie.value);
      }
    };
    await loginViaUi(page, memberA.email, memberA.password);
    await collect();
    await page.goto('/events');
    await addByPassword(page, memberB);
    await collect();
    await switchTo(page, memberA);
    await collect();
    await page.goto('/accounts');
    await expect(page.getByRole('list', { name: 'Accounts on this browser' }).getByRole('listitem')).toHaveCount(2);
    await collect();
    const menu = await openMenu(page);
    await menu.getByRole('menuitem', { name: 'Sign out', exact: true }).click();
    await page.waitForURL(/\/accounts\/choose/);
    await collect();
    expect(secrets.size).toBeGreaterThan(2);

    const storage = await page.evaluate(async () => {
      const dump = (store: Storage) => Object.fromEntries(Array.from({ length: store.length }, (_, i) => store.key(i)!).map((k) => [k, store.getItem(k)]));
      const databases: Record<string, unknown> = {};
      for (const info of await indexedDB.databases()) {
        if (!info.name) continue;
        const db = await new Promise<IDBDatabase>((resolve, reject) => {
          const req = indexedDB.open(info.name!);
          req.onsuccess = () => resolve(req.result);
          req.onerror = () => reject(req.error);
        });
        const stores: Record<string, unknown> = {};
        for (const name of Array.from(db.objectStoreNames)) {
          stores[name] = await new Promise((resolve) => {
            const tx = db.transaction(name, 'readonly');
            const keys = tx.objectStore(name).getAllKeys();
            const values = tx.objectStore(name).getAll();
            tx.oncomplete = () => resolve({ keys: keys.result.map(String), values: values.result });
          });
        }
        db.close();
        databases[info.name] = stores;
      }
      return {
        local: dump(localStorage),
        session: dump(sessionStorage),
        cookie: document.cookie,
        indexedDb: JSON.stringify(databases),
      };
    });
    const haystack = JSON.stringify(storage);
    for (const secret of secrets) expect(haystack.includes(secret), 'a session, group or CSRF token in storage').toBe(false);
    for (const needle of [memberB.email, memberB.id, memberB.name, memberA.email]) {
      expect(haystack.includes(needle), `account data in storage: ${needle}`).toBe(false);
    }
    expect(haystack).not.toMatch(/"accounts"\s*:/);
    await context.close();
  });

  // -------------------------------------------------------------------------------------------
  // Offline check-ins (T13)
  // -------------------------------------------------------------------------------------------

  test('MA-T13-06 Sign out and keep them: pending check-ins stay, the roster goes', async ({ browser }) => {
    const context = await newContext(browser);
    const page = await newPage(context);
    await loginViaUi(page, memberB.email, memberB.password);
    await page.goto('/events');
    await addByPassword(page, staffS);
    await openDesk(page);
    await holdSync(page);
    await context.setOffline(true);
    await scanOffline(page, ticketCodes[0]);
    await context.setOffline(false);
    await expect(page.getByText(pendingNotice(1))).toBeVisible();
    const before = await readOfflineStore(page);
    expect(pendingOf(before, staffS)).toHaveLength(1);
    expect(rostersOf(before, staffS)).toHaveLength(1);

    // Logout Current.
    let menu = await openMenu(page);
    await menu.getByRole('menuitem', { name: 'Sign out', exact: true }).click();
    let guard = page.getByRole('dialog', { name: /check-ins? waiting to sync/ });
    await expect(guard).toBeVisible();
    await guard.getByRole('button', { name: 'Sign out and keep them' }).click();
    await page.waitForURL(/\/accounts\/choose/);
    let after = await readOfflineStore(page);
    expect(pendingOf(after, staffS)).toEqual(pendingOf(before, staffS));
    await expect.poll(async () => rostersOf(await readOfflineStore(page), staffS)).toHaveLength(0);

    // Logout All Accounts, after S signs in again.
    await page.goto('/accounts/add');
    await markDocument(page);
    await fillAddForm(page, staffS.email, staffS.password);
    await waitForNewDocument(page);
    await expect.poll(() => activeEmail(page)).toBe(staffS.email);
    menu = await openMenu(page);
    await expect(menu.getByText(pendingNotice(1))).toBeVisible();
    await menu.getByRole('menuitem', { name: 'Sign out of all accounts on this browser' }).click();
    guard = page.getByRole('dialog', { name: /check-ins? waiting to sync/ });
    await expect(guard.getByText('Check-ins that other accounts recorded offline on this device are kept for those accounts.')).toBeVisible();
    await guard.getByRole('button', { name: 'Sign out and keep them' }).click();
    await expect.poll(() => activeEmail(page)).toBeNull();
    after = await readOfflineStore(page);
    expect(pendingOf(after, staffS)).toEqual(pendingOf(before, staffS));
    await context.close();
  });

  test('MA-T13-08 and MA-T13-10 a switch keeps A’s check-ins; A re-authenticates and syncs them', async ({
    browser,
    request,
  }) => {
    const context = await newContext(browser);
    const page = await newPage(context);
    await loginViaUi(page, memberB.email, memberB.password);
    await page.goto('/events');
    await addByPassword(page, staffS);
    await openDesk(page);
    await holdSync(page);
    await context.setOffline(true);
    const scannedAfter = Date.now();
    await scanOffline(page, ticketCodes[1]);
    await context.setOffline(false);
    const before = pendingOf(await readOfflineStore(page), staffS);
    expect(before).toHaveLength(1);

    // MA-T13-08: the guard offers "Sync now and switch" first; "Switch and keep them".
    await markDocument(page);
    const menu = await openMenu(page);
    await menu.getByRole('menuitem', { name: new RegExp(escapeRegExp(memberB.name)) }).click();
    const guard = page.getByRole('dialog', { name: /check-ins? waiting to sync/ });
    await expect(guard.getByRole('button', { name: 'Sync now and switch' })).toBeFocused();
    await guard.getByRole('button', { name: 'Switch and keep them' }).click();
    await waitForNewDocument(page);
    await expect.poll(() => activeEmail(page)).toBe(memberB.email);
    const asB = await readOfflineStore(page);
    expect(pendingOf(asB, staffS)).toEqual(before);
    await expect.poll(async () => rostersOf(await readOfflineStore(page), staffS)).toHaveLength(0);
    const bMenu = await openMenu(page);
    await expect(bMenu.getByText(/recorded offline/)).toHaveCount(0);
    await closeMenu(page);

    // MA-T13-10: A (privileged) re-authenticates; the retained record syncs with its scan time.
    await page.unroute(SYNC_ROUTE);
    let releaseSync: () => void = () => undefined;
    const syncHeld = new Promise<void>((resolve) => {
      releaseSync = resolve;
    });
    const syncRequests: Request[] = [];
    await context.route(SYNC_ROUTE, async (route) => {
      syncRequests.push(route.request());
      await syncHeld;
      await route.continue();
    });
    const sMenu = await openMenu(page);
    const sItem = sMenu.getByRole('menuitem', { name: new RegExp(escapeRegExp(staffS.name)) });
    await expect(sItem).toContainText("Verify it's you");
    await sItem.click();
    const verify = page.getByRole('dialog', { name: "Verify it's you" });
    await verify.getByLabel('Password').fill(staffS.password);
    await markDocument(page);
    await verify.getByRole('button', { name: 'Continue', exact: true }).click();
    await waitForNewDocument(page);
    await expect.poll(() => syncRequests.length, { timeout: 20_000 }).toBeGreaterThan(0);
    expect(pendingOf(await readOfflineStore(page), staffS).map((entry) => entry.syncClosesAt)).toEqual(
      before.map((entry) => entry.syncClosesAt),
    );
    expect(syncRequests[0].headers()['x-account-context']).toBe(staffS.id);
    releaseSync();
    await expect.poll(async () => pendingOf(await readOfflineStore(page), staffS).length, { timeout: 20_000 }).toBe(0);
    await context.unroute(SYNC_ROUTE);

    const history = await apiJson<{ data: Array<{ ticket_id: string; checked_in_at: string; checked_in_by: { id: string }; synced_at: string | null }> }>(
      request,
      'GET',
      `/api/v1/admin/events/${eventId}/check-ins`,
      admin,
    );
    expect(history.status).toBe(200);
    const row = history.body.data.find((item) => item.ticket_id === ticketCodes[1]);
    expect(row, 'the synced check-in').toBeTruthy();
    expect(row!.checked_in_by.id).toBe(staffS.id);
    expect(row!.synced_at).not.toBeNull();
    const checkedInAt = new Date(row!.checked_in_at).getTime();
    expect(checkedInAt).toBeGreaterThanOrEqual(scannedAfter - 1_000);
    expect(checkedInAt).toBeLessThan(new Date(row!.synced_at!).getTime());
    await context.close();
  });

  test('MA-T13-09 a tab scanning offline as A never stores a scan under B after another tab switched to B', async ({
    browser,
  }) => {
    const context = await newContext(browser);
    const desk = await newPage(context);
    await silenceBroadcasts(desk);
    await loginViaUi(desk, memberB.email, memberB.password);
    await desk.goto('/events');
    await addByPassword(desk, staffS);
    await openDesk(desk);
    const deskNetwork = await context.newCDPSession(desk);
    const offline = (value: boolean) =>
      deskNetwork.send('Network.emulateNetworkConditions', {
        offline: value,
        latency: 0,
        downloadThroughput: -1,
        uploadThroughput: -1,
      });
    await offline(true);
    await scanOffline(desk, ticketCodes[2]);

    const other = await newPage(context);
    // This tab is online as S and would sync S's record at once; the server keeps refusing here.
    await holdSync(other);
    await other.goto('/events');
    await switchTo(other, memberB, { keepPending: true });

    // The desk tab has not learnt of the switch (offline, no broadcast): one more scan. The switch
    // ended S's session here (S is event staff), so the other tab purged S's attendee list (R4):
    // the desk can no longer verify the code offline and refuses it, or, with the list still at
    // hand, stores it under S. It never lands under B.
    await manualCheckIn(desk, ticketCodes[3]);
    const refused = desk.getByText('You are offline and no check-in pack is cached for this event.');
    await expect(desk.getByText(/^Queued offline/).first().or(refused)).toBeVisible();
    const outcome = (await refused.isVisible()) ? 'refused (attendee list purged)' : 'stored under S';
    test.info().annotations.push({ type: 'second scan', description: outcome });
    const stored = await readOfflineStore(desk);
    expect(pendingOf(stored, staffS)).toHaveLength(outcome === 'stored under S' ? 2 : 1);
    expect(pendingOf(stored, memberB)).toHaveLength(0);
    const expected = pendingOf(stored, staffS).length;

    await markDocument(desk);
    await offline(false);
    await waitForNewDocument(desk);
    await expect.poll(() => activeEmail(desk)).toBe(memberB.email);
    expect(pendingOf(await readOfflineStore(desk), staffS)).toHaveLength(expected);
    expect(pendingOf(await readOfflineStore(desk), memberB)).toHaveLength(0);
    const menu = await openMenu(desk);
    await expect(menu.getByText(/recorded offline/)).toHaveCount(0);
    await closeMenu(desk);
    await context.close();
  });

  test('MA-T13-11 records of two owners survive a reload and a restarted browser profile', async () => {
    const userDataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'fcaj-ma-profile-'));
    const launch = () =>
      chromium.launchPersistentContext(userDataDir, {
        ...contextOptions(),
        headless: test.info().project.use.headless ?? true,
      });
    try {
      let context = await launch();
      let page = await newPage(context);
      await holdSync(context);
      await loginViaUi(page, staffS2.email, staffS2.password);
      await openDesk(page);
      await context.setOffline(true);
      await scanOffline(page, ticketCodes[4]);
      await context.setOffline(false);
      await page.goto('/events');
      await addByPassword(page, staffS);
      await openDesk(page);
      await context.setOffline(true);
      await scanOffline(page, ticketCodes[5]);
      await context.setOffline(false);
      const before = await readOfflineStore(page);
      expect(pendingOf(before, staffS)).toHaveLength(1);
      expect(pendingOf(before, staffS2)).toHaveLength(1);

      await page.reload();
      await expect(page.getByText(pendingNotice(1))).toBeVisible();
      expect((await readOfflineStore(page))?.pending).toEqual(before?.pending);

      await context.close();
      context = await launch();
      page = await newPage(context);
      await holdSync(context);
      await page.goto(`/admin/check-in?event=${eventId}`);
      await expect.poll(() => activeEmail(page)).toBe(staffS.email);
      await expect(page.getByText(pendingNotice(1))).toBeVisible();
      expect((await readOfflineStore(page))?.pending).toEqual(before?.pending);
      // Only the active owner's record is shown and readable with its own key.
      const own = await decryptPending(page, staffS);
      expect(own.map((entry) => entry.ticket_id)).toEqual([ticketCodes[5]]);
      await context.close();
    } finally {
      fs.rmSync(userDataDir, { recursive: true, force: true });
    }
  });

  test('MA-T13-17 kiosk: Clear attendee list & sign out purges the roster and keeps pending check-ins', async ({
    browser,
  }) => {
    // Kiosk settings are admin-only; the seeded admin runs this kiosk.
    const kioskOwner: Member = { email: E2E_ADMIN_EMAIL, password: E2E_ADMIN_PASSWORD, name: 'E2E Admin', id: admin.userId };
    const context = await newContext(browser);
    const page = await newPage(context);
    await loginViaUi(page, kioskOwner.email, kioskOwner.password);
    await page.goto(`/admin/check-in?event=${eventId}`);
    await page.getByRole('button', { name: 'Kiosk Settings' }).click();
    await page.getByLabel(/Kiosk Exit PIN/i).fill('654321');
    await page.getByRole('button', { name: 'Save kiosk settings' }).click();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await page.getByRole('button', { name: 'Download offline pack' }).click();
    await expect(page.getByRole('button', { name: 'Refresh offline pack' })).toBeVisible();
    const syncCalls = await holdSync(page);
    await context.setOffline(true);
    await scanOffline(page, ticketCodes[6]);
    await context.setOffline(false);
    await expect(page.getByText(pendingNotice(1))).toBeVisible();
    await page.getByRole('link', { name: /Open Kiosk Mode/i }).click();
    await expect(page).toHaveURL(new RegExp(`/admin/check-in/kiosk\\?event=${eventId}`));
    await page.getByRole('button', { name: 'Lock kiosk' }).click();
    await expect(page.getByText('Kiosk Locked')).toBeVisible();
    const locked = await readOfflineStore(page);
    expect(pendingOf(locked, kioskOwner)).toHaveLength(1);
    expect(rostersOf(locked, kioskOwner)).toHaveLength(1);

    // The discard endpoint refuses a locked kiosk session.
    const discard = await page.evaluate(
      async ({ event, owner }) => {
        const boot = (await (await fetch('/api/v1/auth/bootstrap')).json()) as { csrf_token: string };
        const res = await fetch('/api/v1/me/offline-check-ins/discards', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json', 'X-CSRF-Token': boot.csrf_token, 'X-Account-Context': owner },
          body: JSON.stringify({ event_id: event, count: 1 }),
        });
        return { status: res.status, body: await res.text() };
      },
      { event: eventId, owner: kioskOwner.id },
    );
    expect(discard.status, discard.body).toBe(403);
    expect(discard.body).toContain('kiosk_session_locked');

    syncCalls.length = 0;
    await page.getByRole('button', { name: 'Unlock kiosk' }).click();
    const unlock = page.getByRole('dialog', { name: /Unlock Kiosk/i });
    await unlock.getByRole('button', { name: 'Clear attendee list & sign out' }).click();
    await page.waitForURL(/\/login/);
    await expect.poll(() => activeEmail(page)).toBeNull();
    expect(syncCalls.length, 'online, the sync ran before the sign-out').toBeGreaterThan(0);
    const after = await readOfflineStore(page);
    expect(pendingOf(after, kioskOwner)).toEqual(pendingOf(locked, kioskOwner));
    expect(rostersOf(after, kioskOwner)).toHaveLength(0);
    await context.close();
  });

  test('MA-T13-18 stored pending check-ins hold no attendee name, email or participation type', async ({ browser }) => {
    const context = await newContext(browser);
    const page = await newPage(context);
    await loginViaUi(page, staffS.email, staffS.password);
    await openDesk(page);
    await holdSync(page);
    await context.setOffline(true);
    await scanOffline(page, ticketCodes[7]);
    const raw = await page.evaluate(async (dbName) => {
      const db = await new Promise<IDBDatabase>((resolve, reject) => {
        const req = indexedDB.open(dbName);
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error);
      });
      const values = await new Promise<unknown[]>((resolve) => {
        const tx = db.transaction('pending', 'readonly');
        const req = tx.objectStore('pending').getAll();
        tx.oncomplete = () => resolve(req.result);
      });
      db.close();
      return JSON.stringify(values);
    }, OFFLINE_DB);
    const own = pendingOf(await readOfflineStore(page), staffS);
    expect(own).toHaveLength(1);
    expect(own[0].fields).toEqual(['ciphertext', 'entryId', 'eventId', 'iv', 'keyId', 'ownerPid', 'queuedAt', 'syncClosesAt', 'v']);
    const decrypted = await decryptPending(page, staffS);
    expect(decrypted).toHaveLength(1);
    expect(Object.keys(decrypted[0]).sort()).toEqual(['method', 'scanned_at', 'ticket_code_hash', 'ticket_id']);
    expect(decrypted[0].ticket_id).toBe(ticketCodes[7]);
    const stored = `${raw}\n${JSON.stringify(decrypted)}`;
    for (const word of [...guestNames, '@example.test', 'participation_type', 'attendee']) {
      expect(stored.includes(word), `stored: ${word}`).toBe(false);
    }
    await context.setOffline(false);
    await context.close();
  });

  test('MA-T13-22 offline the browser cannot switch; on reconnect only the active owner syncs', async ({ browser }) => {
    const context = await newContext(browser);
    const page = await newPage(context);
    await holdSync(page);
    await loginViaUi(page, memberB.email, memberB.password);
    await page.goto('/events');
    await addByPassword(page, staffS2);
    await openDesk(page);
    await context.setOffline(true);
    await scanOffline(page, ticketCodes[0]);
    await context.setOffline(false);
    await page.goto('/events');
    await addByPassword(page, staffS);
    await openDesk(page);
    await context.setOffline(true);
    await scanOffline(page, ticketCodes[7]);

    // Offline: a switch cannot reach the server, and the tab stays S.
    const menu = await openMenu(page);
    await menu.getByRole('menuitem', { name: new RegExp(escapeRegExp(memberB.name)) }).click();
    const guard = page.getByRole('dialog', { name: /check-ins? waiting to sync/ });
    await expect(guard.getByRole('button', { name: 'Sync now and switch' })).toBeDisabled();
    await guard.getByRole('button', { name: 'Switch and keep them' }).click();
    await expect(guard).toBeHidden();
    await expect(page.getByRole('dialog', { name: /Switching to/ })).toHaveCount(0);
    await markDocument(page);

    await page.unroute(SYNC_ROUTE);
    const syncs: Request[] = [];
    page.on('request', (req) => {
      if (/\/check-ins\/sync$/.test(new URL(req.url()).pathname)) syncs.push(req);
    });
    const synced = page.waitForResponse((res) => /\/check-ins\/sync$/.test(new URL(res.url()).pathname));
    await context.setOffline(false);
    expect((await synced).status()).toBe(200);
    expect(await isMarkedDocument(page), 'still the same tab, still S').toBe(true);
    await expect.poll(() => activeEmail(page)).toBe(staffS.email);
    for (const req of syncs) {
      expect(req.headers()['x-account-context']).toBe(staffS.id);
      const body = req.postDataJSON() as { entries?: Array<{ ticket_id?: string }> };
      expect((body.entries ?? []).map((entry) => entry.ticket_id)).toEqual([ticketCodes[7]]);
    }
    await expect.poll(async () => pendingOf(await readOfflineStore(page), staffS).length).toBe(0);
    expect(pendingOf(await readOfflineStore(page), staffS2)).toHaveLength(1);
    await context.close();
  });
});

/**
 * Test double of one browser (its cookie jar) and the multi-account API behind it, for the
 * multi-account UI tests (ADR-multi-account 3.5, 3.9). Only the parts these flows need.
 */
import { vi } from 'vitest';
import type { AccountMemberView, UserView } from '../types/api';

export function makeUser(id: string, name: string, email: string, overrides: Partial<UserView> = {}): UserView {
  return {
    id,
    email,
    name,
    role: 'user',
    status: 'active',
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
    ...overrides,
  };
}

export interface FakeMember {
  /** The member pid (`account_id`). */
  id: string;
  user: UserView;
  /** State when this member is not the active one (default `ready`). */
  state?: Exclude<AccountMemberView['state'], 'active'>;
  reason?: AccountMemberView['reason'];
  privileged?: boolean;
}

export interface RecordedRequest {
  method: string;
  path: string;
  url: string;
  headers: Headers;
  body: Record<string, unknown> | null;
}

type Override = (req: RecordedRequest) => Response | Promise<Response> | undefined;

export interface FakeBrowser {
  /** `multi_account.enabled` of bootstrap. */
  enabled: boolean;
  /** An older API: bootstrap has no `multi_account` block. */
  blockMissing: boolean;
  /** An older API: `GET /api/v1/auth/accounts` answers 404. */
  listUnsupported: boolean;
  /** The user of the session cookie. */
  active: UserView | null;
  /** The member row of the active session; `null` when the session is not a member. */
  activeMemberId: string | null;
  /** The browser's group (empty: no group). */
  members: FakeMember[];
  /** Bootstrap reports `out_of_sync` and group requests answer 409 `account_group_changed`. */
  outOfSync: boolean;
  /** Users the login endpoint knows, by email. */
  users: UserView[];
  requests: RecordedRequest[];
  /** Per `METHOD /path` replacement answers; returning `undefined` falls through. */
  overrides: Map<string, Override>;
  calls: (method: string, path: string) => RecordedRequest[];
  on: (key: string, override: Override) => void;
}

let nextMemberSeq = 1;

export function memberId(seq: number): string {
  return `00000000-0000-4000-8000-${String(seq).padStart(12, '0')}`;
}

function brief(user: UserView) {
  return { id: user.id, name: user.name, email: user.email, role: user.role };
}

export function memberView(member: FakeMember, active: boolean): AccountMemberView {
  return {
    id: member.id,
    user: brief(member.user),
    active,
    state: active ? 'active' : (member.state ?? 'ready'),
    reason: active ? null : (member.reason ?? null),
    privileged: member.privileged ?? member.user.role === 'admin',
    added_at: '2026-12-01T00:00:00Z',
    last_active_at: '2026-12-01T00:00:00Z',
  };
}

function json(body: unknown, status = 200): Response {
  return Response.json(body, { status });
}

function error(status: number, code: string, errors?: Record<string, unknown>): Response {
  return json({ error: code, description: code, ...(errors ? { errors } : {}) }, status);
}

/** Installs the fake browser on `globalThis.fetch`. */
export function installFakeBrowser(initial: Partial<FakeBrowser> = {}): FakeBrowser {
  const browser: FakeBrowser = {
    enabled: true,
    blockMissing: false,
    listUnsupported: false,
    active: null,
    activeMemberId: null,
    members: [],
    outOfSync: false,
    users: [],
    requests: [],
    overrides: new Map(),
    calls: (method, path) => browser.requests.filter((r) => r.method === method && r.path === path),
    on: (key, override) => {
      browser.overrides.set(key, override);
    },
    ...initial,
  };

  const list = (): AccountMemberView[] => {
    const views: AccountMemberView[] = [];
    const activeMember = browser.members.find((m) => m.id === browser.activeMemberId) ?? null;
    if (browser.active && !activeMember) {
      views.push({
        id: null,
        user: brief(browser.active),
        active: true,
        state: 'active',
        reason: null,
        privileged: browser.active.role === 'admin',
        added_at: null,
        last_active_at: null,
      });
    }
    if (activeMember) views.push(memberView(activeMember, true));
    for (const member of browser.members) {
      if (member !== activeMember) views.push(memberView(member, false));
    }
    return views;
  };

  const signIn = (user: UserView, body: Record<string, unknown> | null): Response => {
    const addMode = body?.intent === 'add_account';
    if (addMode) {
      if (!browser.enabled) return error(403, 'multi_account_disabled');
      const reauthId = typeof body?.reauth_account_id === 'string' ? body.reauth_account_id : null;
      let member = browser.members.find((m) => m.user.id === user.id) ?? null;
      if (reauthId) {
        const target = browser.members.find((m) => m.id === reauthId);
        if (!target) return error(404, 'account_not_found');
        if (target.user.id !== user.id) return error(409, 'reauth_account_mismatch');
        member = target;
      }
      if (!member) {
        if (browser.members.length === 0 && browser.active) {
          // The first add adopts the current session as the first member.
          const first: FakeMember = { id: memberId(1000 + nextMemberSeq++), user: browser.active };
          browser.members.push(first);
          browser.activeMemberId = first.id;
        }
        if (browser.members.length >= 5) return error(409, 'account_limit_reached', { limit: 5 });
        member = { id: memberId(nextMemberSeq++), user };
        browser.members.push(member);
      }
      member.state = 'ready';
      member.reason = null;
      browser.activeMemberId = member.id;
    } else {
      browser.activeMemberId = browser.members.find((m) => m.user.id === user.id)?.id ?? null;
    }
    browser.active = user;
    return json({ user, csrf_token: `a.${user.id}`, expires_in: 3600 });
  };

  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url;
    const method = (init?.method ?? 'GET').toUpperCase();
    const path = new URL(url, 'https://app.test').pathname;
    let body: Record<string, unknown> | null = null;
    if (typeof init?.body === 'string' && init.body.length > 0) {
      try {
        body = JSON.parse(init.body) as Record<string, unknown>;
      } catch {
        body = null;
      }
    }
    const req: RecordedRequest = { method, path, url, headers: new Headers(init?.headers), body };
    browser.requests.push(req);
    const override = browser.overrides.get(`${method} ${path}`);
    const replaced = override ? await override(req) : undefined;
    if (replaced) return replaced;

    const current = browser.active;
    const groupCount = browser.members.length;

    if (method === 'GET' && path === '/api/v1/auth/bootstrap') {
      const block = browser.blockMissing
        ? undefined
        : {
            enabled: browser.enabled,
            ...(browser.enabled && groupCount > 0 && !browser.outOfSync ? { account_count: groupCount } : {}),
            ...(browser.enabled && browser.outOfSync ? { out_of_sync: true } : {}),
          };
      return json({
        authenticated: Boolean(current),
        user: current,
        csrf_token: current ? `a.${current.id}` : 'p.guest',
        google_oauth_enabled: true,
        ...(block ? { multi_account: block } : {}),
        ...(current ? { session_expires_in: 3600 } : {}),
      });
    }
    if (method === 'GET' && path === '/api/v1/auth/csrf') {
      return json({ csrf_token: current ? `a.${current.id}` : 'p.guest' });
    }
    if (path.startsWith('/api/v1/auth/accounts')) {
      if (browser.listUnsupported) return error(404, 'not_found');
      if (!browser.enabled) return error(403, 'multi_account_disabled');
      if (browser.outOfSync && path !== '/api/v1/auth/accounts/regroup' && path !== '/api/v1/auth/accounts/logout-all') {
        return error(409, 'account_group_changed');
      }
    }
    if (method === 'GET' && path === '/api/v1/auth/accounts') {
      if (!current && groupCount === 0) return error(401, 'unauthorized');
      return json({ enabled: true, limit: 5, accounts: list() });
    }
    if (method === 'POST' && path === '/api/v1/auth/accounts/switch') {
      const target = browser.members.find((m) => m.id === body?.account_id);
      if (!target) return error(404, 'account_not_found');
      if (current && !browser.members.some((m) => m.id === browser.activeMemberId) && groupCount >= 5) {
        return error(409, 'account_limit_reached', { limit: 5 });
      }
      if (target.id !== browser.activeMemberId) {
        if (target.state === 'unavailable') {
          return error(403, 'account_unavailable', { reason: target.reason ?? 'suspended' });
        }
        if (target.state === 'reauth_required') {
          return error(403, 'account_reauth_required', {
            reason: target.reason ?? 'session_ended',
            account_id: target.id,
            allowed_methods: ['password'],
          });
        }
      }
      browser.active = target.user;
      browser.activeMemberId = target.id;
      return json({
        user: target.user,
        csrf_token: `a.${target.user.id}`,
        expires_in: 3600,
        account: memberView(target, true),
      });
    }
    if (method === 'POST' && path === '/api/v1/auth/accounts/remove') {
      const target = browser.members.find((m) => m.id === body?.account_id);
      if (!target) return error(404, 'account_not_found');
      browser.members = browser.members.filter((m) => m !== target);
      const signedOut = target.id === browser.activeMemberId;
      if (signedOut) {
        browser.active = null;
        browser.activeMemberId = null;
      }
      return json({ signed_out: signedOut, remaining: browser.members.length });
    }
    if (method === 'POST' && path === '/api/v1/auth/accounts/logout-all') {
      browser.members = [];
      browser.active = null;
      browser.activeMemberId = null;
      return json({ signed_out: true, remaining: 0 });
    }
    if (method === 'POST' && path === '/api/v1/auth/accounts/regroup') {
      if (!browser.outOfSync) return error(409, 'account_group_in_sync');
      browser.outOfSync = false;
      browser.members = [];
      browser.activeMemberId = null;
      return json({ regrouped: true });
    }
    if (method === 'POST' && path === '/api/v1/auth/logout') {
      browser.members = browser.members.filter((m) => m.id !== browser.activeMemberId);
      browser.active = null;
      browser.activeMemberId = null;
      return new Response(null, { status: 204 });
    }
    if (method === 'POST' && path === '/api/v1/auth/login') {
      const user = browser.users.find((u) => u.email === body?.email);
      if (!user || body?.password !== 'Password123!') return error(401, 'invalid_credentials');
      return signIn(user, body);
    }
    return error(404, 'not_found');
  });

  return browser;
}

/** `BroadcastChannel` that delivers to the other instances of this page (tests only). */
export class MockBroadcastChannel {
  static channels = new Map<string, Set<MockBroadcastChannel>>();
  readonly name: string;
  private listeners = new Set<(event: MessageEvent) => void>();

  constructor(name: string) {
    this.name = name;
    let group = MockBroadcastChannel.channels.get(name);
    if (!group) {
      group = new Set();
      MockBroadcastChannel.channels.set(name, group);
    }
    group.add(this);
  }

  addEventListener(type: string, cb: (event: MessageEvent) => void) {
    if (type === 'message') this.listeners.add(cb);
  }

  removeEventListener(type: string, cb: (event: MessageEvent) => void) {
    if (type === 'message') this.listeners.delete(cb);
  }

  postMessage(data: unknown) {
    for (const target of MockBroadcastChannel.channels.get(this.name) ?? []) {
      if (target === this) continue;
      const evt = new MessageEvent('message', { data });
      for (const listener of target.listeners) listener(evt);
    }
  }

  close() {
    MockBroadcastChannel.channels.get(this.name)?.delete(this);
    this.listeners.clear();
  }
}

const originalBroadcastChannel = globalThis.BroadcastChannel;

/** Replaces `BroadcastChannel`; returns the messages other tabs would receive. */
export function installBroadcastChannel(): { messages: unknown[]; restore: () => void } {
  MockBroadcastChannel.channels.clear();
  globalThis.BroadcastChannel = MockBroadcastChannel as unknown as typeof BroadcastChannel;
  const observer = new MockBroadcastChannel('eventhub-auth');
  const messages: unknown[] = [];
  observer.addEventListener('message', (event) => messages.push(event.data));
  return {
    messages,
    restore: () => {
      observer.close();
      MockBroadcastChannel.channels.clear();
      globalThis.BroadcastChannel = originalBroadcastChannel;
    },
  };
}

/** Collects the toasts the app requested (`components/ui/shadcn/toast`). */
export function collectToasts(): { messages: string[]; stop: () => void } {
  const messages: string[] = [];
  const onToast = (event: Event) => {
    const detail = (event as CustomEvent<{ message: unknown }>).detail;
    messages.push(String(detail?.message ?? ''));
  };
  window.addEventListener('fcaj:toast', onToast);
  return { messages, stop: () => window.removeEventListener('fcaj:toast', onToast) };
}

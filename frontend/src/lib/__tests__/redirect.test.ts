import { afterEach, describe, expect, it } from 'vitest';
import {
  authReturnPathFor,
  clearRememberedAuthReturnPath,
  loginPath,
  peekRememberedAuthReturnPath,
  readNextParam,
  rememberAuthReturnPath,
  removeQueryParamFromAddressBar,
  safeInternalPath,
  safeReturnPath,
  withNextParam,
} from '../redirect';

afterEach(() => {
  window.localStorage.clear();
  window.history.replaceState(null, '', '/');
});

describe('safeInternalPath', () => {
  it('accepts same-origin paths only', () => {
    expect(safeInternalPath('/events/ev-1?tab=x#y')).toBe('/events/ev-1?tab=x#y');
    for (const bad of ['//evil.test', '/\\evil.test', 'https://evil.test', 'javascript:alert(1)', 'events', '/a\nb', '', null, 42]) {
      expect(safeInternalPath(bad)).toBeNull();
    }
  });

  it('reads and writes next', () => {
    expect(readNextParam('?next=%2Fevents%2Fev-1')).toBe('/events/ev-1');
    expect(readNextParam('?next=%2F%2Fevil.test')).toBeNull();
    expect(withNextParam('/register', '/events/ev-1?x=1')).toBe('/register?next=%2Fevents%2Fev-1%3Fx%3D1');
    expect(withNextParam('/register', '//evil')).toBe('/register');
    expect(loginPath('/me')).toBe('/login?next=%2Fme');
  });

  it('keeps next on auth pages and drops tokens from the return path', () => {
    expect(authReturnPathFor('/events/ev-1', '?tab=a')).toBe('/events/ev-1?tab=a');
    expect(authReturnPathFor('/login', '?next=%2Fevents%2Fev-1')).toBe('/events/ev-1');
    expect(authReturnPathFor('/reset-password', '?token=secret')).toBeNull();
    expect(authReturnPathFor('/me/email-change', '?token=secret&x=1')).toBeNull();
    expect(authReturnPathFor('/events/ev-1', '?token=secret&x=1')).toBe('/events/ev-1?x=1');
  });

  it('remembers a safe path for the e-mail round trip and expires it', () => {
    rememberAuthReturnPath('/events/ev-1');
    expect(peekRememberedAuthReturnPath()).toBe('/events/ev-1');
    clearRememberedAuthReturnPath();
    expect(peekRememberedAuthReturnPath()).toBeNull();
    rememberAuthReturnPath('//evil');
    expect(peekRememberedAuthReturnPath()).toBeNull();
    window.localStorage.setItem('fcaj:auth-return-path', JSON.stringify({ path: '/x', at: Date.now() - 2 * 86_400_000 }));
    expect(peekRememberedAuthReturnPath()).toBeNull();
  });

  it('removes the token from the address bar and keeps the rest', () => {
    window.history.replaceState({ idx: 3 }, '', '/verify-email?token=abc&x=1#h');
    removeQueryParamFromAddressBar('token');
    expect(window.location.pathname + window.location.search + window.location.hash).toBe('/verify-email?x=1#h');
    expect(window.history.state).toEqual({ idx: 3 });
  });
});

describe('round 2 · return paths never carry one-time tokens', () => {
  it('drops token parameters and refuses token pages as targets', () => {
    expect(safeReturnPath('/events/ev-1?token=secret&tab=x')).toBe('/events/ev-1?tab=x');
    expect(safeReturnPath('/events/ev-1?TOKEN=a&token=b')).toBe('/events/ev-1');
    for (const page of ['/verify-email?token=a', '/reset-password?token=a', '/unsubscribe?token=a', '/me/email-change?token=a', '/me/email-ownership?token=a', '/Verify-Email/', '/me/email-change', '/login?next=%2Fme', '/register']) {
      expect(safeReturnPath(page)).toBeNull();
    }
  });

  it('builds links without tokens', () => {
    expect(withNextParam('/register', '/events/ev-1?token=secret')).toBe('/register?next=%2Fevents%2Fev-1');
    expect(withNextParam('/register', '/reset-password?token=secret')).toBe('/register');
    expect(loginPath('/me/email-change?token=secret')).toBe('/login');
    expect(readNextParam('?next=%2Fevents%2Fev-1%3Ftoken%3Dsecret')).toBe('/events/ev-1');
    expect(readNextParam('?next=%2Fverify-email%3Ftoken%3Dsecret')).toBeNull();
    expect(authReturnPathFor('/login', '?next=%2Fevents%2Fev-1%3Ftoken%3Dsecret')).toBe('/events/ev-1');
  });

  it('never stores a token in localStorage', () => {
    rememberAuthReturnPath('/events/ev-1?token=secret&x=1');
    expect(window.localStorage.getItem('fcaj:auth-return-path')).not.toContain('secret');
    expect(peekRememberedAuthReturnPath()).toBe('/events/ev-1?x=1');
    rememberAuthReturnPath('/verify-email?token=secret');
    expect(window.localStorage.getItem('fcaj:auth-return-path')).toBeNull();
    // A value written before this rule is filtered on read too.
    window.localStorage.setItem('fcaj:auth-return-path', JSON.stringify({ path: '/reset-password?token=secret', at: Date.now() }));
    expect(peekRememberedAuthReturnPath()).toBeNull();
  });
});

describe('rebase on main (#60/#61) · one sanitizer, at least as strict as main', () => {
  it('keeps main limits: length 256, no fragment, no //, \\ or control characters', () => {
    expect(safeReturnPath(`/events/${'a'.repeat(240)}`)).toBe(`/events/${'a'.repeat(240)}`);
    expect(safeReturnPath(`/events/${'a'.repeat(260)}`)).toBeNull();
    for (const bad of ['/events#x', '//evil.test', '/events\\evil', '/events/\u0007', '/events/@evil', '/events/https://evil.test']) {
      expect(safeReturnPath(bad)).toBeNull();
    }
  });

  it('keeps main allow-list semantics', () => {
    for (const ok of ['/', '/events', '/events/ev-1?tab=a', '/me', '/me/events/ev-1', '/settings/notifications', '/admin', '/admin/events', '/privacy', '/terms', '/my/events']) {
      expect(safeReturnPath(ok)).toBe(ok);
    }
    for (const refused of ['/speakers', '/certificates', '/unknown']) {
      expect(safeReturnPath(refused)).toBeNull();
    }
  });

  it('strips every auth query key that main rejected, in any case', () => {
    expect(safeReturnPath('/events/ev-1?code=x&state=y&Mfa_Challenge_Token=z&oauth_error=q&TOKEN=t&tab=a')).toBe('/events/ev-1?tab=a');
    expect(readNextParam('?next=%2Fevents%2Fev-1%3Fcode%3Dabc')).toBe('/events/ev-1');
    expect(withNextParam('/register', '/me?state=abc')).toBe('/register?next=%2Fme');
  });
});

describe('UX5 login return destinations', () => {
  it.each([
    "/series",
    "/series/abc?view=events",
    "/topic-bank",
    "/topic-bank/topic-1?view=all",
    "/speakers/speaker-1",
    "/certificates/cert-1",
    "/me/participations/p-1/certificate",
    "/events/event-1?apply=1",
  ])('preserves %s', (path) => {
    expect(safeReturnPath(path)).toBe(path);
  });

  it.each([
    "https://outside.test/series",
    "//outside.test/series",
    "/\\outside.test",
    "/series/a\nb",
    "/series//abc",
    "/series/abc/extra",
    "/series-fake/abc",
    "/topic-bank-fake",
    "/speakers",
    "/certificates",
    "/adminish",
    "/series/..",
    "/series/%2e%2E",
    "/series/abc/../xyz",
    "/events/%2Fabc",
    "/series/abc%5Cdef",
    "/series/abc%252fdef",
    "/series/%00abc",
    "/series/%FF",
    "/me/%65mail-change",
    "/me/email-change ",
    "/topic-bank#fragment",
  ])('rejects %s', (path) => {
    expect(safeReturnPath(path)).toBeNull();
  });

  it.each([
    "token",
    "code",
    "state",
    "oauth_error",
    "mfa_challenge_token",
    "%74oken",
    "%63ode",
    "%73tate",
    "oauth%5ferror",
    "%6Dfa_challenge_token",
  ])('scrubs the auth query key %s', (key) => {
    const path = '/topic-bank/topic-1?view=all';
    expect(safeReturnPath(`${path}&${key}=secret`)).toBe(path);
  });
});

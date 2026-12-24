import { describe, expect, it } from 'vitest';
import { classifyPath, landingAfterSwitch, type RouteAccess } from '../routeAccess';
import { ACCOUNT_PATHS, LEGACY_ACCOUNT_PATH } from '../redirect';
import { pageRoutes } from '../../routes';

/** The guard of every route in `routes.tsx` (ADR-multi-account 3.9.4). A new route must be added here. */
const EXPECTED: Record<string, RouteAccess> = {
  '/': 'public',
  '/events': 'public',
  '/events/:eventId': 'public',
  '/series': 'public',
  '/series/:seriesId': 'public',
  '/topic-bank': 'public',
  '/topic-bank/:topicId': 'public',
  '/resources': 'public',
  '/members/:memberId': 'public',
  '/members/:memberId/contributions': 'public',
  '/leaderboard': 'public',
  '/impact': 'public',
  '/speakers/:speakerId': 'public',
  '/certificates': 'public',
  '/certificates/:certificateCode': 'public',
  '/unsubscribe': 'public',
  '/rsvp/reconfirm': 'public',
  '/privacy': 'public',
  '/privacy-policy': 'public',
  '/terms': 'public',
  '/terms-of-service': 'public',
  '/login': 'guest_only',
  '/register': 'guest_only',
  '/verify-email': 'public',
  '/forgot-password': 'public',
  '/reset-password': 'public',
  '/account-suspended': 'public',
  '/accounts/add': 'accounts',
  '/accounts/choose': 'accounts',
  '/accounts': 'accounts',
  '/me': 'auth',
  '/me/engagement': 'auth',
  [ACCOUNT_PATHS.profile]: 'auth',
  [ACCOUNT_PATHS.notifications]: 'auth',
  [ACCOUNT_PATHS.security]: 'auth',
  [ACCOUNT_PATHS.appearance]: 'auth',
  '/me/email-ownership': 'auth',
  '/me/email-change': 'auth',
  [LEGACY_ACCOUNT_PATH]: 'auth',
  '/events/:eventId/apply': 'auth',
  '/events/:eventId/directory': 'auth',
  '/me/events/:eventId': 'auth',
  '/me/participations': 'auth',
  '/me/registrations': 'auth',
  '/me/participations/:participationId/ticket': 'auth',
  '/me/participations/:participationId/certificate': 'auth',
  '/me/submissions/:submissionId': 'auth',
  '/me/speaker-submissions/:submissionId/feedback-digest/print': 'auth',
  '/me/staff-events': 'auth',
  '/me/notifications': 'auth',
  '/admin/check-in': 'staff',
  '/admin/check-in/kiosk': 'staff',
  '/admin/events': 'admin',
  '/admin/series': 'admin',
  '/admin/topic-bank': 'admin',
  '/admin/analytics/compare': 'admin',
  '/admin/analytics': 'admin',
  '/admin/events/new': 'admin',
  '/admin/events/prep-templates': 'admin',
  '/admin/events/:eventId': 'staff',
  '/admin/events/:eventId/lucky-draw/present': 'staff',
  '/admin/events/:eventId/live-polls/present': 'staff',
  '/admin/events/:eventId/feedback/present': 'staff',
  '/admin/events/:eventId/edit': 'admin',
  '/admin/registrations': 'staff',
  '/admin/participation-tracking': 'admin',
  '/admin/registrations/:registrationId': 'staff',
  '/admin/review': 'staff',
  '/admin/submissions/:submissionId': 'staff',
  '/admin/users': 'admin',
  '/admin/sponsors': 'admin',
  '/admin/resources': 'staff',
  '/admin/users/:userId': 'admin',
  '/admin/notifications': 'admin',
  '/admin/chatops': 'admin',
  '/admin/settings': 'admin',
  '/admin/contributions': 'admin',
  '/admin/health': 'admin',
  '/admin/audit-logs': 'admin',
  '*': 'public',
};

function routePatterns(): string[] {
  return pageRoutes.flatMap((group) => (group.children ?? []).map((route) => route.path ?? ''));
}

function samplePath(pattern: string): string {
  return pattern === '*' ? '/no-such-page' : pattern.replace(/:[^/]+/g, 'id-1');
}

const admin = { role: 'admin' as const };
const member = { role: 'user' as const };

describe('classifyPath', () => {
  it('classifies every route of routes.tsx by the guard of its element', () => {
    const patterns = routePatterns();
    expect(new Set(patterns)).toEqual(new Set(Object.keys(EXPECTED)));
    for (const pattern of patterns) {
      expect([pattern, classifyPath(samplePath(pattern))]).toEqual([pattern, EXPECTED[pattern]]);
    }
  });

  it('ignores the query and fragment', () => {
    expect(classifyPath('/admin/users?page=2#top')).toBe('admin');
    expect(classifyPath('/me/events/ev-1?tab=ticket')).toBe('auth');
  });
});

describe('landingAfterSwitch (ADR 3.9.4, MA-T4-07)', () => {
  it('MA-T4-07: an admin page is kept only for an admin; an ordinary account lands on /', () => {
    expect(landingAfterSwitch('/admin/events/ev-1/edit', member, { privileged: false })).toBe('/');
    expect(landingAfterSwitch('/admin/users', member, { privileged: true })).toBe('/');
    expect(landingAfterSwitch('/admin/users?page=2', admin, { privileged: true })).toBe('/admin/users?page=2');
  });

  it('an event-staff page is kept for an admin or a privileged member only', () => {
    expect(landingAfterSwitch('/admin/check-in', member, { privileged: true })).toBe('/admin/check-in');
    expect(landingAfterSwitch('/admin/check-in', admin, null)).toBe('/admin/check-in');
    expect(landingAfterSwitch('/admin/check-in', member, { privileged: false })).toBe('/');
    expect(landingAfterSwitch('/admin/events/ev-1', member, null)).toBe('/');
  });

  it('keeps public and signed-in pages with their query and fragment', () => {
    expect(landingAfterSwitch('/events/ev-1?tab=agenda#talks', member, null)).toBe('/events/ev-1?tab=agenda#talks');
    expect(landingAfterSwitch('/me/events/ev-1', member, null)).toBe('/me/events/ev-1');
    expect(landingAfterSwitch(ACCOUNT_PATHS.security, member, null)).toBe(ACCOUNT_PATHS.security);
  });

  it('sends the sign-in flow, token pages, account pages and unsafe paths home', () => {
    for (const from of [
      '/login?next=%2Fme',
      '/register',
      '/accounts',
      '/accounts/add?next=%2Fevents',
      '/accounts/choose',
      '/me/email-change?token=secret',
      '/reset-password?token=secret',
      'https://evil.test/admin',
      '//evil.test/me',
      '',
    ]) {
      expect([from, landingAfterSwitch(from, admin, { privileged: true })]).toEqual([from, '/']);
    }
    expect(landingAfterSwitch(null, member, null)).toBe('/');
    expect(landingAfterSwitch(undefined, member, null)).toBe('/');
  });
});

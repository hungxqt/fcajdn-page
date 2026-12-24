export type Role = 'guest' | 'user' | 'admin';

export interface RouteSpec {
  /** File-name slug, unique per role. */
  slug: string;
  /** Path with `{key}` placeholders resolved from global-setup ids. */
  path: string;
  roles: Role[];
  /** Extra CSS selectors to mask on this route only. */
  mask?: string[];
}

const ALL: Role[] = ['guest', 'user', 'admin'];

export const ROUTES: RouteSpec[] = [
  // public
  { slug: 'home', path: '/', roles: ['guest', 'user'] },
  { slug: 'events', path: '/events', roles: ALL },
  { slug: 'events-calendar', path: '/events?view=calendar', roles: ['guest'] },
  { slug: 'event-detail-in-person', path: '/events/{eventInPerson}', roles: ALL },
  { slug: 'event-detail-online', path: '/events/{eventOnline}', roles: ['guest'] },
  { slug: 'event-detail-hybrid', path: '/events/{eventHybrid}', roles: ['guest'] },
  { slug: 'event-feedback', path: '/events/{eventOnline}#feedback', roles: ['guest', 'user'] },
  { slug: 'series', path: '/series', roles: ['guest'] },
  { slug: 'series-detail', path: '/series/{series}', roles: ['guest'] },
  { slug: 'topic-bank', path: '/topic-bank', roles: ['guest', 'user'] },
  { slug: 'topic-detail', path: '/topic-bank/{topic}', roles: ['user'] },
  { slug: 'resources', path: '/resources', roles: ['guest'] },
  { slug: 'impact', path: '/impact', roles: ['guest'] },
  { slug: 'privacy', path: '/privacy', roles: ['guest'] },
  { slug: 'terms', path: '/terms', roles: ['guest'] },
  { slug: 'certificates', path: '/certificates', roles: ['guest'] },
  { slug: 'speaker', path: '/speakers/{speaker}', roles: ['guest'] },
  { slug: 'member', path: '/members/{member}', roles: ['guest'] },
  { slug: 'leaderboard', path: '/leaderboard', roles: ['guest', 'user'] },
  // Fixture months (visual/README.md "Seed data"): January 2001 has no rows, February 2001 two members.
  { slug: 'leaderboard-empty', path: '/leaderboard?period=month&year=2001&month=1', roles: ['guest'] },
  { slug: 'leaderboard-two-members', path: '/leaderboard?period=month&year=2001&month=2', roles: ['guest'] },
  { slug: 'member-contributions', path: '/members/{leaderMember}/contributions', roles: ['guest'] },
  { slug: 'not-found', path: '/does-not-exist', roles: ['guest'] },
  { slug: 'forgot-password', path: '/forgot-password', roles: ['guest'] },
  { slug: 'account-suspended', path: '/account-suspended', roles: ['guest'] },
  // guest only (GuestOnly redirects signed-in users)
  { slug: 'login', path: '/login', roles: ['guest'] },
  { slug: 'register', path: '/register', roles: ['guest'] },
  // user
  { slug: 'me', path: '/me', roles: ['user'] },
  { slug: 'me-engagement', path: '/me/engagement', roles: ['user'] },
  { slug: 'me-staff-events', path: '/me/staff-events', roles: ['user'] },
  { slug: 'me-inbox', path: '/me/notifications', roles: ['user'] },
  { slug: 'me-profile', path: '/me/profile', roles: ['user'] },
  { slug: 'me-profile-notifications', path: '/me/profile/notifications', roles: ['user'] },
  { slug: 'me-profile-security', path: '/me/profile/security', roles: ['user'] },
  { slug: 'me-profile-appearance', path: '/me/profile/appearance', roles: ['user'] },
  { slug: 'me-event-pending', path: '/me/events/{eventInPerson}', roles: ['user'] },
  { slug: 'me-event-ticket', path: '/me/events/{eventOnline}', roles: ['user'] },
  { slug: 'event-directory', path: '/events/{eventOnline}/directory', roles: ['user'] },
  { slug: 'event-apply', path: '/events/{eventInPerson}/apply', roles: ['user'] },
  { slug: 'admin-forbidden', path: '/admin/events', roles: ['user'] },
  { slug: 'me-ticket', path: '/me/participations/{ticketParticipation}/ticket', roles: ['user'] },
  { slug: 'me-submission', path: '/me/submissions/{submission}', roles: ['user'] },
  { slug: 'me-feedback-digest-print', path: '/me/speaker-submissions/{submission}/feedback-digest/print', roles: ['user'] },
  // admin
  { slug: 'admin-events', path: '/admin/events', roles: ['admin'] },
  { slug: 'admin-events-new', path: '/admin/events/new', roles: ['admin'] },
  { slug: 'admin-prep-templates', path: '/admin/events/prep-templates', roles: ['admin'] },
  { slug: 'admin-event-detail', path: '/admin/events/{eventInPerson}', roles: ['admin'] },
  { slug: 'admin-event-detail-draft', path: '/admin/events/{eventDraft}', roles: ['admin'] },
  { slug: 'admin-event-edit', path: '/admin/events/{eventInPerson}/edit', roles: ['admin'] },
  { slug: 'admin-event-feedback', path: '/admin/events/{eventOnline}?tab=feedback', roles: ['admin'] },
  { slug: 'admin-lucky-draw-present', path: '/admin/events/{eventOnline}/lucky-draw/present', roles: ['admin'] },
  { slug: 'admin-live-polls-present', path: '/admin/events/{eventOnline}/live-polls/present', roles: ['admin'] },
  { slug: 'admin-feedback-present', path: '/admin/events/{eventOnline}/feedback/present', roles: ['admin'] },
  { slug: 'admin-series', path: '/admin/series', roles: ['admin'] },
  { slug: 'admin-topic-bank', path: '/admin/topic-bank', roles: ['admin'] },
  { slug: 'admin-analytics', path: '/admin/analytics', roles: ['admin'] },
  { slug: 'admin-compare-events', path: '/admin/analytics/compare', roles: ['admin'] },
  { slug: 'admin-compare-events-report', path: '/admin/analytics/compare?event_a={eventInPerson}&event_b={eventOnline}', roles: ['admin'] },
  { slug: 'admin-check-in', path: '/admin/check-in', roles: ['admin'] },
  { slug: 'admin-registrations', path: '/admin/registrations', roles: ['admin'] },
  { slug: 'admin-registration-detail', path: '/admin/registrations/{registration}', roles: ['admin'] },
  { slug: 'admin-participation-tracking', path: '/admin/participation-tracking', roles: ['admin'] },
  { slug: 'admin-review', path: '/admin/review', roles: ['admin'] },
  { slug: 'admin-submission-detail', path: '/admin/submissions/{submission}', roles: ['admin'] },
  { slug: 'admin-users', path: '/admin/users', roles: ['admin'] },
  { slug: 'admin-user-detail', path: '/admin/users/{user}', roles: ['admin'] },
  { slug: 'admin-sponsors', path: '/admin/sponsors', roles: ['admin'] },
  { slug: 'admin-resources', path: '/admin/resources', roles: ['admin'] },
  { slug: 'admin-notifications', path: '/admin/notifications', roles: ['admin'] },
  { slug: 'admin-chatops', path: '/admin/chatops', roles: ['admin'] },
  { slug: 'admin-settings', path: '/admin/settings', roles: ['admin'] },
  { slug: 'admin-contributions', path: '/admin/contributions', roles: ['admin'] },
  { slug: 'admin-health', path: '/admin/health', roles: ['admin'] },
  { slug: 'admin-audit-logs', path: '/admin/audit-logs', roles: ['admin'] },
];

/** Routes in routes.tsx that the harness does not shoot, with the reason. */
export const SKIPPED: { path: string; reason: string }[] = [
  { path: '/verify-email', reason: 'needs a token from the verification email' },
  { path: '/reset-password', reason: 'needs a token from the reset email' },
  { path: '/unsubscribe', reason: 'needs a token from an email footer link' },
  { path: '/rsvp/reconfirm', reason: 'needs a token from the reconfirmation email' },
  { path: '/me/email-change', reason: 'needs a token from the email-change mail' },
  { path: '/me/email-ownership', reason: 'needs a token from the ownership mail' },
  { path: '/certificates/:certificateCode', reason: 'needs an issued certificate, which the seed cannot create; /certificates covers the page' },
  { path: '/me/participations/:participationId/certificate', reason: 'needs an issued certificate; e2e/theme-ink.spec.ts and share-cards.spec.ts cover it with a mocked API' },
  { path: '/admin/check-in/kiosk', reason: 'starts a kiosk session lock; e2e/kiosk-and-badges.spec.ts covers it in the chromium and chromium-ink projects' },
  { path: '/settings/notifications', reason: 'legacy alias that renders the same AccountPage as /me/profile/notifications, covered there' },
  { path: '/me/participations', reason: 'legacy redirect to /me, covered there' },
  { path: '/me/registrations', reason: 'legacy redirect to /me, covered there' },
  { path: '/privacy-policy', reason: 'redirects to /privacy, covered there' },
  { path: '/terms-of-service', reason: 'redirects to /terms, covered there' },
  { path: '/events/:id/apply as guest', reason: 'redirects to /login, covered there' },
];


/**
 * Server-computed ages and timestamps change every minute even with a frozen client clock.
 * They are rewritten in the DOM to a fixed placeholder (not covered by an overlay, because an
 * overlay is sized by the text and its size changes with the text).
 *
 * Every rule is scoped:
 *  - `routes`: regex source tested against the page pathname. Outside these routes the rule must
 *    match nothing; `pages.shot.ts` fails the shot if it does.
 *  - `selector`: the component-owned element (a row, or the node that holds the text).
 *  - `label` (optional): the row is only used when its label element's whole text (whitespace
 *    collapsed) matches the anchored `pattern`.
 *  - `target` (optional): selector, relative to the matched element, of the value node to rewrite.
 *    Default is the matched element itself.
 *  - `pattern`/`replacement`: regex applied to the target's text.
 *  - `max`: most nodes this rule may change on one page; more fails the shot.
 *
 * Each rule says which API field it hides. Rows whose value is a plain count are not listed.
 */
export interface Redaction {
  id: string;
  routes: string;
  selector: string;
  label?: { selector: string; pattern: string };
  target?: string;
  pattern: string;
  replacement: string;
  max: number;
}

export const REDACTIONS: Redaction[] = [
  {
    // registration.pending_age_seconds, AdminRegistrationDetailPage header line
    id: 'reg-detail-pending-age',
    routes: '^/admin/registrations/[^/]+$',
    selector: 'div.flex.flex-wrap.text-xs.tabular-nums > span',
    pattern: '^Time pending review: .+$',
    replacement: 'Time pending review: 00 min',
    max: 1,
  },
  {
    // item.pending_age_seconds, AdminRegistrationsQueuePage applied-at cell
    id: 'queue-pending-age',
    routes: '^/admin/registrations$',
    selector: 'td.tabular-nums > div.mt-1',
    pattern: '^Pending: .+$',
    replacement: 'Pending: 00 min',
    max: 1,
  },
  {
    // waitlisted_at vs now, AdminWaitlistPage line "Joined the waitlist at <fixed> · Waited <age>"
    id: 'waitlist-wait-age',
    routes: '^/admin/waitlist$',
    selector: 'div.text-xs.tabular-nums.mt-1',
    pattern: ' · Waited .+$',
    replacement: ' · Waited 00 min',
    max: 0,
  },
  {
    // capacityBreakdown.oldest_pending_age_seconds, AdminEventHeaderStats ledger row
    id: 'event-detail-oldest-pending',
    routes: '^/admin/events/(?!new$)[^/]+$',
    selector: '.capacity-metric-row',
    label: { selector: ':scope > span', pattern: '^Oldest pending application age \\(threshold \\d+\\s*h\\)$' },
    target: ':scope > strong',
    pattern: '^.+$',
    replacement: '00 min',
    max: 1,
  },
  {
    // outbox.oldest_unfinished_age_secs and invariants.pending_oldest_age_secs (seconds since the
    // oldest record was created, so it grows with the clock), AdminHealthPage ledgers
    id: 'health-oldest-age',
    routes: '^/admin/health$',
    selector: '.capacity-metric-row',
    label: { selector: ':scope > span', pattern: '^(Oldest unfinished record|Longest-waiting application)$' },
    target: ':scope > strong',
    pattern: '^.+$',
    replacement: '00 min',
    max: 2,
  },
  {
    // data.generated_at, AdminHealthPage subtitle
    id: 'health-generated-at',
    routes: '^/admin/health$',
    selector: 'p.page-subtitle',
    label: { selector: ':scope', pattern: '^Last checked: .+$' },
    target: ':scope > strong',
    pattern: '^.+$',
    replacement: '00/00/0000, 00:00',
    max: 1,
  },
];

/** Selectors masked with an overlay on every shot (opt-in only). */
export const GLOBAL_MASKS = ['[data-visual-mask]'];

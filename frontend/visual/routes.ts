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
  { slug: 'events', path: '/events', roles: ALL },
  { slug: 'event-detail-in-person', path: '/events/{eventInPerson}', roles: ALL },
  { slug: 'event-detail-online', path: '/events/{eventOnline}', roles: ['guest'] },
  { slug: 'event-detail-hybrid', path: '/events/{eventHybrid}', roles: ['guest'] },
  { slug: 'not-found', path: '/khong-ton-tai', roles: ['guest'] },
  { slug: 'forgot-password', path: '/forgot-password', roles: ['guest'] },
  { slug: 'account-suspended', path: '/account-suspended', roles: ['guest'] },
  // guest only (GuestOnly redirects signed-in users)
  { slug: 'login', path: '/login', roles: ['guest'] },
  { slug: 'register', path: '/register', roles: ['guest'] },
  // user
  { slug: 'me', path: '/me', roles: ['user'] },
  { slug: 'settings-notifications', path: '/settings/notifications', roles: ['user'] },
  { slug: 'me-participations', path: '/me/participations', roles: ['user'] },
  { slug: 'me-registrations', path: '/me/registrations', roles: ['user'] },
  { slug: 'event-apply', path: '/events/{eventInPerson}/apply', roles: ['user'] },
  { slug: 'admin-forbidden', path: '/admin/events', roles: ['user'] },
  { slug: 'me-ticket', path: '/me/participations/{ticketParticipation}/ticket', roles: ['user'] },
  { slug: 'me-submission', path: '/me/submissions/{submission}', roles: ['user'] },
  // admin
  { slug: 'admin-events', path: '/admin/events', roles: ['admin'] },
  { slug: 'admin-events-new', path: '/admin/events/new', roles: ['admin'] },
  { slug: 'admin-event-detail', path: '/admin/events/{eventInPerson}', roles: ['admin'] },
  { slug: 'admin-event-detail-draft', path: '/admin/events/{eventDraft}', roles: ['admin'] },
  { slug: 'admin-event-edit', path: '/admin/events/{eventInPerson}/edit', roles: ['admin'] },
  { slug: 'admin-check-in', path: '/admin/check-in', roles: ['admin'] },
  { slug: 'admin-registrations', path: '/admin/registrations', roles: ['admin'] },
  { slug: 'admin-registration-detail', path: '/admin/registrations/{registration}', roles: ['admin'] },
  { slug: 'admin-waitlist', path: '/admin/waitlist', roles: ['admin'] },
  { slug: 'admin-review', path: '/admin/review', roles: ['admin'] },
  { slug: 'admin-submission-detail', path: '/admin/submissions/{submission}', roles: ['admin'] },
  { slug: 'admin-users', path: '/admin/users', roles: ['admin'] },
  { slug: 'admin-user-detail', path: '/admin/users/{user}', roles: ['admin'] },
  { slug: 'admin-notifications', path: '/admin/notifications', roles: ['admin'] },
  { slug: 'admin-settings', path: '/admin/settings', roles: ['admin'] },
  { slug: 'admin-health', path: '/admin/health', roles: ['admin'] },
  { slug: 'admin-audit-logs', path: '/admin/audit-logs', roles: ['admin'] },
];

/** Routes in App.tsx that the harness does not shoot, with the reason. */
export const SKIPPED: { path: string; reason: string }[] = [
  { path: '/verify-email', reason: 'needs a token from the verification email' },
  { path: '/reset-password', reason: 'needs a token from the reset email' },
  { path: '/unsubscribe', reason: 'needs a token from an email footer link' },
  { path: '/me/email-change', reason: 'needs a token from the email-change mail' },
  { path: '/me/email-ownership', reason: 'needs a token from the ownership mail' },
  { path: '/ (redirect)', reason: 'redirects to /events, covered there' },
  { path: '/events/:id/apply as guest', reason: 'redirects to /login, covered there' },
];

/**
 * Server-computed ages and timestamps change every minute even with a frozen client clock.
 * They are rewritten in the DOM to a fixed placeholder (not covered by an overlay, because an
 * overlay is sized by the text and its size changes with the text). Only the known elements are
 * touched; anything else, such as the "30 phút" duration badge, is left as rendered.
 */
export interface Redaction {
  /** Elements without child elements whose text matches `pattern`... */
  leaf?: { pattern: string; replacement: string };
  /** ...or metric rows: when the first child's text matches `label`, the last child's text becomes `replacement`. */
  row?: { selector: string; label: string; replacement: string };
  /** ...or fixed selector: its text becomes `replacement`. Only used with `routes`. */
  fixed?: { selector: string; replacement: string; routes: string[] };
}

export const REDACTIONS: Redaction[] = [
  // admin/registrations/:id header: "Thời gian chờ duyệt: 1 giờ"
  { leaf: { pattern: '^Th\\u1eddi gian ch\\u1edd duy\\u1ec7t: .+$', replacement: 'Th\u1eddi gian ch\u1edd duy\u1ec7t: 00 ph\u00fat' } },
  // admin/registrations queue cell: "Chờ duyệt: 1 giờ"
  { leaf: { pattern: '^Ch\\u1edd duy\\u1ec7t: .+$', replacement: 'Ch\u1edd duy\u1ec7t: 00 ph\u00fat' } },
  // admin/waitlist: " · Đã chờ 1 giờ"
  { leaf: { pattern: '\\u0110\\u00e3 ch\\u1edd (V\\u1eeba m\\u1edbi|\\d+ (ph\\u00fat|gi\\u1edd|ng\\u00e0y)( \\d+ gi\\u1edd)?)', replacement: '\u0110\u00e3 ch\u1edd 00 ph\u00fat' } },
  // admin/events/:id capacity ledger and admin/health: "...lâu nhất / cũ nhất ..." rows
  { row: { selector: '.capacity-metric-row', label: 'l\\u00e2u nh\\u1ea5t|c\\u0169 nh\\u1ea5t', replacement: '00 ph\u00fat' } },
  // admin/health: "Kiểm tra gần nhất: <generated_at>"
  { fixed: { selector: '.page-subtitle strong', replacement: '00/00/0000, 00:00', routes: ['/admin/health'] } },
];

/** Selectors masked with an overlay on every shot (opt-in only). */
export const GLOBAL_MASKS = ['[data-visual-mask]'];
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
  { path: '/me/participations/:id/ticket', reason: 'seed has no approved registration (dev.user is pending); approving would mutate shared data' },
  { path: '/me/submissions/:id', reason: 'seed has no speaker submission' },
  { path: '/admin/submissions/:id', reason: 'seed has no speaker submission' },
  { path: '/ (redirect)', reason: 'redirects to /events, covered there' },
  { path: '/events/:id/apply as guest', reason: 'redirects to /login, covered there' },
];

/** Server-computed ages/timestamps (differ every minute even with a frozen client clock). Masked on every shot by text. */
export const AGE_TEXT_MASKS: RegExp[] = [
  /^\d+ (gi\u00e2y|ph\u00fat|gi\u1edd|ng\u00e0y)( \d+ (ph\u00fat|gi\u1edd))?$/,
  /(Ch\u1edd duy\u1ec7t|Th\u1eddi gian ch\u1edd duy\u1ec7t):/,
];

/** Selectors masked on every shot (QR codes and other non-deterministic pixels). */
export const GLOBAL_MASKS = ['canvas', '[data-visual-mask]', '.qr-code', 'svg[data-qr]',
  '.page-subtitle strong', // health: "generated_at" timestamp
];

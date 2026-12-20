/**
 * Which guard protects a path, and where a tab lands after it switched or re-authenticated to
 * another account (ADR-multi-account 3.9.4). The landing is decided from the server's answer
 * alone (the new user's role and the member's `privileged` flag), so an admin page is never
 * kept for an account that cannot open it.
 */
import { isValidElement } from 'react';
import { matchRoutes } from 'react-router-dom';
import { AccountRoute } from '../components/layout/AppRouteShell';
import {
  GuestOnly,
  RequireAccountsContext,
  RequireAdmin,
  RequireAuth,
  RequireEventStaffOrAdmin,
} from '../components/layout/Guards';
import { pageRoutes } from '../routes';
import type { AccountMemberView, UserView } from '../types/api';
import { isNonReturnPath, safeInternalPath } from './redirect';

export type RouteAccess = 'public' | 'guest_only' | 'auth' | 'admin' | 'staff' | 'accounts';

const SAME_ORIGIN = 'https://same-origin.invalid';

/** The guard of the page `path` renders (`matchRoutes` over the app's route objects). */
export function classifyPath(path: string): RouteAccess {
  const pathname = new URL(path, SAME_ORIGIN).pathname;
  const matches = matchRoutes(pageRoutes, pathname);
  const element = matches?.[matches.length - 1]?.route.element;
  if (!isValidElement(element)) return 'public';
  switch (element.type) {
    case GuestOnly:
      return 'guest_only';
    case RequireAuth:
    case AccountRoute:
      return 'auth';
    case RequireAdmin:
      return 'admin';
    case RequireEventStaffOrAdmin:
      return 'staff';
    case RequireAccountsContext:
      return 'accounts';
    default:
      return 'public';
  }
}

/**
 * Where a tab goes after it became `user` while showing `fromPath`: a public page or another
 * signed-in page is kept; an admin page only for an admin; an event-staff page only for an
 * admin or a privileged member; the sign-in flow, token pages and account pages go to `/`.
 */
export function landingAfterSwitch(
  fromPath: string | null | undefined,
  user: Pick<UserView, 'role'>,
  account: Pick<AccountMemberView, 'privileged'> | null | undefined,
): string {
  const target = safeInternalPath(fromPath ?? '/') ?? '/';
  const { pathname } = new URL(target, SAME_ORIGIN);
  if (isNonReturnPath(pathname)) return '/';
  switch (classifyPath(pathname)) {
    case 'public':
    case 'auth':
      return target;
    case 'admin':
      return user.role === 'admin' ? target : '/';
    case 'staff':
      return user.role === 'admin' || account?.privileged === true ? target : '/';
    default:
      return '/';
  }
}

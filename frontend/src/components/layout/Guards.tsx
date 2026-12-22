import { useEffect, useState, type ReactNode } from 'react';
import { Link, Navigate, useLocation } from 'react-router-dom';
import { useAuth } from '../../context/AuthContext';
import {
  DEFAULT_AFTER_LOGIN_PATH,
  accountAuthReturnPath,
  readNextParam,
  safeReturnPath,
  withNextParam,
} from '../../lib/redirect';
import { getMyEmailOwnershipPolicy, listMyStaffEvents } from '../../lib/api';
import type { EventStaffRole, UserView } from '../../types/api';
import { LoadingState } from '../ui/Feedback';
import { Card } from '../ui/Card';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';

/**
 * A signed-out page whose browser still holds other accounts goes to the account chooser instead
 * of the sign-in page, carrying the same return path (ADR-multi-account 3.9.5).
 */
function SignedOutRedirect({ chooser, returnPath }: { chooser: boolean; returnPath: string }) {
  if (chooser) return <Navigate to={withNextParam('/accounts/choose', returnPath)} replace />;
  return <Navigate to="/login" state={{ from: returnPath }} replace />;
}

export function RequireAuth({ children }: { children: ReactNode }) {
  const { user, loading, sessionError, suspendedReason, refreshUser, accountChooserState } = useAuth();
  const location = useLocation();

  if (loading) {
    return <LoadingState label="Checking your session…" />;
  }

  if (suspendedReason) {
    return <Navigate to="/account-suspended" replace />;
  }

  if (!user && sessionError) {
    return (
      <Card>
        <Alert tone="destructive" title="Could not verify session">
          {sessionError}
        </Alert>
        <div className="mt-4">
          <Button type="button" onClick={() => void refreshUser()}>
            Retry
          </Button>
        </div>
      </Card>
    );
  }

  if (!user) {
    const redirect = accountAuthReturnPath(location.pathname, location.search, location.hash);
    return <SignedOutRedirect chooser={Boolean(accountChooserState)} returnPath={redirect} />;
  }

  return <>{children}</>;
}

function useAdminMfaEnforcement(
  user: UserView | null,
  loading: boolean,
  isAdmin: boolean,
): boolean {
  const [mfaPolicyUserId, setMfaPolicyUserId] = useState<string | null>(null);
  const needsEnrollmentCheck = Boolean(!loading && user && isAdmin && !user.mfa_enabled);
  const policyRequiresAdminMfa = Boolean(user && mfaPolicyUserId === user.id);

  useEffect(() => {
    if (!needsEnrollmentCheck || !user) {
      return;
    }
    let active = true;
    const controller = new AbortController();
    getMyEmailOwnershipPolicy(controller.signal)
      .then((policy) => {
        if (active && policy.require_mfa_for_admins) {
          setMfaPolicyUserId(user.id);
        }
      })
      .catch(() => {});
    return () => {
      active = false;
      controller.abort();
    };
  }, [needsEnrollmentCheck, user]);

  return policyRequiresAdminMfa;
}

export function RequireAdmin({ children }: { children: ReactNode }) {
  const {
    user,
    loading,
    sessionError,
    isAdmin,
    suspendedReason,
    adminMfaEnrollmentRequired,
    refreshUser,
    accountChooserState,
  } = useAuth();
  const location = useLocation();
  const policyRequiresAdminMfa = useAdminMfaEnforcement(user, loading, isAdmin);

  if (loading) {
    return <LoadingState label="Checking access…" />;
  }

  if (suspendedReason) {
    return <Navigate to="/account-suspended" replace />;
  }

  if (!user && sessionError) {
    return (
      <Card>
        <Alert tone="destructive" title="Could not verify session">
          {sessionError}
        </Alert>
        <div className="mt-4">
          <Button type="button" onClick={() => void refreshUser()}>
            Retry
          </Button>
        </div>
      </Card>
    );
  }

  if (!user) {
    const redirect = `${location.pathname}${location.search}`;
    return <SignedOutRedirect chooser={Boolean(accountChooserState)} returnPath={redirect} />;
  }

  if (!isAdmin) {
    return (
      <Card>
        <Alert tone="destructive" title="Access denied">
          The admin area is only available to admin accounts.
        </Alert>
        <div className="mt-4">
          <Button asChild>
            <Link to="/events">Back to events</Link>
          </Button>
        </div>
      </Card>
    );
  }

  if (!user.mfa_enabled && (adminMfaEnrollmentRequired || policyRequiresAdminMfa)) {
    return (
      <Card>
        <Alert tone="warning" title="Two-factor authentication (2FA) required">
          Your organization requires admins to enable two-factor authentication (2FA) before
          accessing the admin area. Set up an authenticator app in your account settings.
        </Alert>
        <div className="mt-4">
          <Button asChild>
            <Link to="/settings/notifications#mfa-security">Set up 2FA now</Link>
          </Button>
        </div>
      </Card>
    );
  }

  return <>{children}</>;
}

/**
 * Allows global admins (subject to MFA enforcement) as well as authenticated non-admin users who
 * hold an active scoped event staff assignment (`API-121`), optionally restricted to `allowedRoles`.
 */
export function RequireEventStaffOrAdmin({
  children,
  allowedRoles,
}: {
  children: ReactNode;
  allowedRoles?: readonly EventStaffRole[];
}) {
  const {
    user,
    loading,
    sessionError,
    isAdmin,
    suspendedReason,
    adminMfaEnrollmentRequired,
    refreshUser,
    accountChooserState,
  } = useAuth();
  const location = useLocation();
  const policyRequiresAdminMfa = useAdminMfaEnforcement(user, loading, isAdmin);
  const rolesKey = allowedRoles?.slice().sort().join(',') ?? '*';
  const expectedKey = !loading && user && !isAdmin ? `${user.id}:${rolesKey}` : null;
  const [staffCheck, setStaffCheck] = useState<{ key: string; allowed: boolean } | null>(null);

  useEffect(() => {
    if (!expectedKey) return undefined;
    let active = true;
    const controller = new AbortController();
    const roleFilter = allowedRoles && allowedRoles.length === 1 ? allowedRoles[0] : undefined;

    listMyStaffEvents({ staff_role: roleFilter, page_size: 20, signal: controller.signal })
      .then((res) => {
        if (!active) return;
        const allowed = allowedRoles
          ? res.data.some((ev) => allowedRoles.includes(ev.staff_role))
          : res.data.length > 0;
        setStaffCheck({ key: expectedKey, allowed });
      })
      .catch(() => {
        if (active) {
          setStaffCheck({ key: expectedKey, allowed: false });
        }
      });

    return () => {
      active = false;
      controller.abort();
    };
  }, [allowedRoles, expectedKey]);

  if (loading) {
    return <LoadingState label="Checking access…" />;
  }

  if (suspendedReason) {
    return <Navigate to="/account-suspended" replace />;
  }

  if (!user && sessionError) {
    return (
      <Card>
        <Alert tone="destructive" title="Could not verify session">
          {sessionError}
        </Alert>
        <div className="mt-4">
          <Button type="button" onClick={() => void refreshUser()}>
            Retry
          </Button>
        </div>
      </Card>
    );
  }

  if (!user) {
    const redirect = `${location.pathname}${location.search}`;
    return <SignedOutRedirect chooser={Boolean(accountChooserState)} returnPath={redirect} />;
  }

  if (isAdmin) {
    if (!user.mfa_enabled && (adminMfaEnrollmentRequired || policyRequiresAdminMfa)) {
      return (
        <Card>
          <Alert tone="warning" title="Two-factor authentication (2FA) required">
            Your organization requires admins to enable two-factor authentication (2FA) before
            accessing the admin area. Set up an authenticator app in your account settings.
          </Alert>
          <div className="mt-4">
            <Button asChild>
              <Link to="/settings/notifications#mfa-security">Set up 2FA now</Link>
            </Button>
          </div>
        </Card>
      );
    }
    return <>{children}</>;
  }

  if (staffCheck?.key !== expectedKey) {
    return <LoadingState label="Checking staff access…" />;
  }

  if (!staffCheck.allowed) {
    return (
      <Card>
        <Alert tone="destructive" title="Access denied">
          This area is only available to admins and assigned event staff.
        </Alert>
        <div className="mt-4">
          <Button asChild>
            <Link to="/events">Back to events</Link>
          </Button>
        </div>
      </Card>
    );
  }

  return <>{children}</>;
}

export function GuestOnly({ children }: { children: ReactNode }) {
  const { user, loading } = useAuth();
  const location = useLocation();

  if (loading) {
    return <LoadingState label="Loading…" />;
  }

  if (user) {
    const navState = location.state as { from?: string } | null;
    const target =
      safeReturnPath(navState?.from) ??
      readNextParam(new URLSearchParams(location.search)) ??
      DEFAULT_AFTER_LOGIN_PATH;
    return <Navigate to={target} replace />;
  }

  return <>{children}</>;
}

/**
 * Pages of this browser's account list (`/accounts/add`, `/accounts/choose`, `/accounts`): open
 * when multi-account is on and the browser is signed in, or in chooser state (no active account,
 * other accounts still listed). Otherwise guests go to the sign-in page and signed-in users home
 * (ADR-multi-account 3.9.5).
 */
export function RequireAccountsContext({ children }: { children: ReactNode }) {
  const {
    user,
    loading,
    sessionError,
    suspendedReason,
    refreshUser,
    multiAccountEnabled,
    accountChooserState,
  } = useAuth();
  const location = useLocation();

  if (loading) {
    return <LoadingState label="Checking your accounts…" />;
  }

  if (suspendedReason) {
    return <Navigate to="/account-suspended" replace />;
  }

  if (!user && sessionError) {
    return (
      <Card>
        <Alert tone="destructive" title="Could not verify session">
          {sessionError}
        </Alert>
        <div className="mt-4">
          <Button type="button" onClick={() => void refreshUser()}>
            Retry
          </Button>
        </div>
      </Card>
    );
  }

  if (multiAccountEnabled && (user || accountChooserState)) {
    return <>{children}</>;
  }

  if (user) {
    return <Navigate to="/" replace />;
  }
  return <Navigate to={withNextParam('/login', readNextParam(location.search))} replace />;
}

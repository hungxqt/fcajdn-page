import { useEffect, useState, type ReactNode } from 'react';
import { Link, Navigate, useLocation } from 'react-router-dom';
import { useAuth } from '../../context/AuthContext';
import { getMyEmailOwnershipPolicy } from '../../lib/api';
import { LoadingState } from '../ui/Feedback';
import { Card } from '../ui/Card';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';

export function RequireAuth({ children }: { children: ReactNode }) {
  const { user, loading, sessionError, suspendedReason, refreshUser } = useAuth();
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
    const redirect = `${location.pathname}${location.search}`;
    return <Navigate to="/login" state={{ from: redirect }} replace />;
  }

  return <>{children}</>;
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
  } = useAuth();
  const location = useLocation();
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
    return <Navigate to="/login" state={{ from: redirect }} replace />;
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

export function GuestOnly({ children }: { children: ReactNode }) {
  const { user, loading } = useAuth();

  if (loading) {
    return <LoadingState label="Loading…" />;
  }

  if (user) {
    return <Navigate to="/events" replace />;
  }

  return <>{children}</>;
}

import type { ReactNode } from 'react';
import { Link, Navigate, useLocation } from 'react-router-dom';
import { useAuth } from '../../context/AuthContext';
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
  const { user, loading, sessionError, isAdmin, suspendedReason, refreshUser } = useAuth();
  const location = useLocation();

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
          <Link to="/events" className="btn btn-primary">
            Back to events
          </Link>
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

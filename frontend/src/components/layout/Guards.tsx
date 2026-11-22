import { useEffect, useState, type ReactNode } from 'react';
import { Link, Navigate, useLocation } from 'react-router-dom';
import { useAuth } from '../../context/AuthContext';
import { useI18n } from '../../i18n/I18nContext';
import { getMyEmailOwnershipPolicy } from '../../lib/api';
import { LoadingState } from '../ui/Feedback';
import { Card } from '../ui/Card';
import { Alert } from '../ui/Alert';

export function RequireAuth({ children }: { children: ReactNode }) {
  const { user, loading, suspendedReason } = useAuth();
  const { t } = useI18n();
  const location = useLocation();

  if (loading) {
    return <LoadingState label={t('guards.loadingSession')} />;
  }

  if (suspendedReason) {
    return <Navigate to="/account-suspended" replace />;
  }

  if (!user) {
    const redirect = `${location.pathname}${location.search}`;
    return <Navigate to="/login" state={{ from: redirect }} replace />;
  }

  return <>{children}</>;
}

export function RequireAdmin({ children }: { children: ReactNode }) {
  const { user, loading, isAdmin, suspendedReason, adminMfaEnrollmentRequired } = useAuth();
  const { t } = useI18n();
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
    return <LoadingState label={t('guards.checkingAccess')} />;
  }

  if (suspendedReason) {
    return <Navigate to="/account-suspended" replace />;
  }

  if (!user) {
    const redirect = `${location.pathname}${location.search}`;
    return <Navigate to="/login" state={{ from: redirect }} replace />;
  }

  if (!isAdmin) {
    return (
      <Card>
        <Alert tone="destructive" title={t('guards.adminOnlyTitle')}>
          {t('guards.adminOnlyDesc')}
        </Alert>
        <div className="mt-4">
          <Link to="/events" className="btn btn-primary">
            {t('guards.adminOnlyAction')}
          </Link>
        </div>
      </Card>
    );
  }

  if (!user.mfa_enabled && (adminMfaEnrollmentRequired || policyRequiresAdminMfa)) {
    return (
      <Card>
        <Alert tone="warning" title={t('guards.adminMfaRequiredTitle')}>
          {t('guards.adminMfaRequiredDesc')}
        </Alert>
        <div className="mt-4">
          <Link to="/me#mfa-security" className="btn btn-primary">
            {t('guards.adminMfaSetupAction')}
          </Link>
        </div>
      </Card>
    );
  }

  return <>{children}</>;
}

export function GuestOnly({ children }: { children: ReactNode }) {
  const { user, loading } = useAuth();
  const { t } = useI18n();

  if (loading) {
    return <LoadingState label={t('guards.loadingGuest')} />;
  }

  if (user) {
    return <Navigate to="/events" replace />;
  }

  return <>{children}</>;
}

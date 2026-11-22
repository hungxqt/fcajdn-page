import { Link, useLocation } from 'react-router-dom';
import { Alert } from '../../components/ui/Alert';
import { Card } from '../../components/ui/Card';
import { useAuth } from '../../context/AuthContext';
import { useI18n } from '../../i18n/I18nContext';
import { useDocumentTitle } from '../../lib/useDocumentTitle';

export function AccountSuspendedPage() {
  const { t } = useI18n();
  const { suspendedReason, deactivatedReason, clearSuspendedFlag, clearDeactivatedFlag } =
    useAuth();
  const location = useLocation();
  const navState = location.state as {
    accountDeactivated?: boolean;
    status?: string;
    reason?: string;
  } | null;

  const isDeactivated = Boolean(
    deactivatedReason || navState?.accountDeactivated || navState?.status === 'deactivated',
  );

  useDocumentTitle(isDeactivated ? t('routes.accountDeactivated') : t('routes.accountSuspended'));

  const handleClearFlags = () => {
    clearSuspendedFlag();
    clearDeactivatedFlag?.();
  };

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title page-title-md">
          {isDeactivated ? t('auth.suspended.deactivatedTitle') : t('auth.suspended.suspendedTitle')}
        </h1>
        <Alert tone="destructive" className="mt-4">
          {isDeactivated
            ? deactivatedReason || navState?.reason || t('auth.suspended.deactivatedFallbackAlert')
            : suspendedReason || t('auth.suspended.suspendedFallbackAlert')}
        </Alert>
        <p className="text-sm text-muted mt-4">
          {isDeactivated ? t('auth.suspended.deactivatedHelp') : t('auth.suspended.suspendedHelp')}
        </p>
        <div className="flex items-center gap-2 mt-6 flex-wrap">
          <Link to="/events" className="btn btn-primary" onClick={handleClearFlags}>
            {t('auth.suspended.viewEventsBtn')}
          </Link>
          <Link to="/login" className="btn btn-secondary" onClick={handleClearFlags}>
            {t('auth.suspended.tryAnotherAccountBtn')}
          </Link>
        </div>
      </Card>
    </div>
  );
}

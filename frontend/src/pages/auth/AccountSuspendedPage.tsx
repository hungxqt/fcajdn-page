import { Link, useLocation } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { Alert } from '../../components/ui/Alert';
import { useAuth } from '../../context/AuthContext';
import { useDocumentTitle } from '../../lib/useDocumentTitle';

export function AccountSuspendedPage() {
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

  useDocumentTitle(isDeactivated ? 'Account deactivated' : 'Account suspended');

  const handleClearFlags = () => {
    clearSuspendedFlag();
    clearDeactivatedFlag?.();
  };

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title text-2xl!">
          {isDeactivated ? 'Account deactivated' : 'Account suspended'}
        </h1>
        <Alert tone="destructive" className="mt-4">
          {isDeactivated
            ? deactivatedReason ||
              navState?.reason ||
              'This account has been permanently deactivated and cannot sign in or perform any actions.'
            : suspendedReason ||
              'Your account is currently suspended and cannot sign in or perform any actions.'}
        </Alert>
        <p className="text-sm text-muted mt-4">
          {isDeactivated
            ? 'Account deactivation is permanent and cannot be reversed. You can still view public events or sign in with another account.'
            : 'If you think this is a mistake, contact the platform admin for help restoring access.'}
        </p>
        <div className="flex items-center gap-2 mt-6">
          <Link to="/events" className="btn btn-primary" onClick={handleClearFlags}>
            View public events
          </Link>
          <Link to="/login" className="btn btn-secondary" onClick={handleClearFlags}>
            Try another account
          </Link>
        </div>
      </Card>
    </div>
  );
}

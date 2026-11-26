import { useEffect, useState } from 'react';
import { Link, useLocation, useNavigate } from 'react-router-dom';
import { CheckCircle2, ShieldCheck } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { useAuth } from '../../context/AuthContext';
import { ApiError, confirmEmailOwnership } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';

export function EmailOwnershipConfirmPage() {
  useDocumentTitle('Verify email ownership');
  const { user, refreshUser } = useAuth();
  const location = useLocation();
  const navigate = useNavigate();

  const [token, setToken] = useState<string>(() => {
    const params = new URLSearchParams(location.search);
    return params.get('token')?.trim() ?? '';
  });
  const [status, setStatus] = useState<'idle' | 'submitting' | 'confirmed' | 'error'>('idle');
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [confirmedAt, setConfirmedAt] = useState<string | null>(null);

  useEffect(() => {
    if (!location.search) return;
    const params = new URLSearchParams(location.search);
    if (!params.has('token')) return;

    const extracted = params.get('token')?.trim() ?? '';
    if (extracted) {
      Promise.resolve().then(() => {
        setToken(extracted);
      });
    }

    params.delete('token');
    const nextSearch = params.toString();
    const nextUrl = `${location.pathname}${nextSearch ? `?${nextSearch}` : ''}`;
    navigate(nextUrl, { replace: true });
  }, [location.pathname, location.search, navigate]);

  if (!user) return null;

  const alreadyProven = user.email_ownership?.status === 'proven';

  const handleConfirm = async () => {
    if (!token || status === 'submitting') return;
    setStatus('submitting');
    setErrorMsg(null);
    try {
      const res = await confirmEmailOwnership(token);
      setToken('');
      setConfirmedAt(res.email_ownership.verified_at);
      await refreshUser();
      setStatus('confirmed');
    } catch (err) {
      if (err instanceof ApiError && err.code === 'invalid_token') {
        const refreshed = await refreshUser();
        if (refreshed?.email_ownership?.status === 'proven') {
          setToken('');
          setConfirmedAt(refreshed.email_ownership.verified_at);
          setStatus('confirmed');
          return;
        }
      }
      setStatus('error');
      setErrorMsg(getFriendlyErrorMessage(err));
    }
  };

  return (
    <div className="auth-container">
      <Card>
        <div className="ui-flex ui-items-center ui-gap-2">
          <ShieldCheck size={20} aria-hidden="true" />
          <h1 className="ui-m-0 text-2xl font-semibold tracking-heading text-text-strong">
            Verify email ownership
          </h1>
        </div>

        <div className="ui-mt-4 ui-flex-col ui-gap-3">
          <div className="text-sm text-muted">
            Signed-in account: <strong>{user.name}</strong> ({user.email})
          </div>
          <div>
            <Badge tone={alreadyProven || status === 'confirmed' ? 'ink' : 'neutral'}>
              {alreadyProven || status === 'confirmed' ? (
                <>
                  <CheckCircle2 size={13} aria-hidden="true" />
                  <span>Email ownership verified</span>
                </>
              ) : (
                <span>Email not verified</span>
              )}
            </Badge>
          </div>
        </div>

        {status === 'confirmed' ? (
          <div className="ui-mt-4 ui-flex-col ui-gap-4">
            <Alert tone="success">
              Email ownership verified
              {confirmedAt ? ` on ${formatEventDateTime(confirmedAt)}` : ''}.
            </Alert>
            <div>
              <Button asChild>
                <Link to="/settings/notifications">Back to account</Link>
              </Button>
            </div>
          </div>
        ) : alreadyProven ? (
          <div className="ui-mt-4 ui-flex-col ui-gap-4">
            <Alert tone="info">
              This account previously verified email ownership
              {user.email_ownership?.verified_at
                ? ` (${formatEventDateTime(user.email_ownership.verified_at)})`
                : ''}
              .
            </Alert>
            <div>
              <Button asChild>
                <Link to="/settings/notifications">Back to account</Link>
              </Button>
            </div>
          </div>
        ) : !token ? (
          <div className="ui-mt-4 ui-flex-col ui-gap-4">
            <Alert tone="warning">
              This link has no confirmation token, or the token has already been used. Open the link
              from your email again, or request a new link in Account settings.
            </Alert>
            <div>
              <Button asChild variant="outline">
                <Link to="/settings/notifications#email-ownership">Back to account</Link>
              </Button>
            </div>
          </div>
        ) : (
          <div className="ui-mt-4 ui-flex-col ui-gap-4">
            {status === 'error' && errorMsg ? (
              <Alert tone="destructive">{errorMsg}</Alert>
            ) : null}

            <p className="text-sm text-muted ui-m-0">
              Confirm that the signed-in account controls <strong>{user.email}</strong>.
            </p>

            <div className="ui-flex ui-items-center ui-gap-3 ui-flex-wrap">
              <Button
                variant="primary"
                loading={status === 'submitting'}
                onClick={() => void handleConfirm()}
              >
                Confirm email ownership
              </Button>
              <Button asChild variant="secondary">
                <Link to="/me">Cancel</Link>
              </Button>
            </div>
          </div>
        )}
      </Card>
    </div>
  );
}

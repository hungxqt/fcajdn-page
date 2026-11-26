import { useEffect, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { useAuth } from '../../context/AuthContext';
import { confirmEmailChange } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { setCsrfToken } from '../../lib/csrf';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';

export function EmailChangeConfirmPage() {
  useDocumentTitle('Confirm email change');
  const { user, setUserDirectly } = useAuth();
  const [searchParams, setSearchParams] = useSearchParams();

  // Capture query token once on mount, then strip it from URL so it does not leak via Referer/history.
  const [token] = useState<string>(() => searchParams.get('token')?.trim() ?? '');
  const [confirming, setConfirming] = useState(false);
  const [confirmedEmail, setConfirmedEmail] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useEffect(() => {
    if (searchParams.has('token')) {
      const next = new URLSearchParams(searchParams);
      next.delete('token');
      setSearchParams(next, { replace: true });
    }
  }, [searchParams, setSearchParams]);

  const handleConfirm = async () => {
    if (!token || confirming) return;
    setConfirming(true);
    setErrorMsg(null);
    try {
      const res = await confirmEmailChange(token);
      if (res.csrf_token) {
        setCsrfToken(res.csrf_token);
      }
      setUserDirectly(res.user);
      setConfirmedEmail(res.user.email);
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setConfirming(false);
    }
  };

  if (confirmedEmail) {
    return (
      <div className="auth-container">
        <Card>
          <h1 className="ui-m-0 text-2xl font-semibold tracking-heading text-text-strong">
            Email changed
          </h1>
          <Alert tone="success" className="ui-mt-4">
            Your account email has been updated to <strong>{confirmedEmail}</strong>. Your new
            session is active, and your previous sessions have been revoked.
          </Alert>
          <div className="[margin-top:var(--spacing-5)] ui-flex ui-gap-3 ui-flex-wrap">
            <Button asChild>
              <Link to="/settings/notifications">Back to account</Link>
            </Button>
          </div>
        </Card>
      </div>
    );
  }

  return (
    <div className="auth-container">
      <Card>
        <h1 className="ui-m-0 text-2xl font-semibold tracking-heading text-text-strong">
          Confirm email change
        </h1>

        {!token ? (
          <>
            <Alert tone="destructive" className="ui-mt-4">
              This confirmation link is invalid or is missing its verification token. Create a new
              request from your account page.
            </Alert>
            <div className="[margin-top:var(--spacing-5)]">
              <Button asChild variant="secondary">
                <Link to="/settings/notifications">Back to account</Link>
              </Button>
            </div>
          </>
        ) : (
          <div className="ui-flex-col ui-gap-4 ui-mt-4">
            {user ? (
              <div className="text-sm text-muted">
                <div>
                  Account: <strong className="text-primary">{user.name}</strong> ({user.email})
                </div>
                {user.pending_email_change ? (
                  <div className="[margin-top:var(--spacing-1)]">
                    New email:{' '}
                    <strong className="text-primary">
                      {user.pending_email_change.pending_email}
                    </strong>{' '}
                    • Expires:{' '}
                    <span className="tabular-nums">
                      {formatEventDateTime(user.pending_email_change.expires_at)}
                    </span>
                  </div>
                ) : null}
              </div>
            ) : null}

            <p className="text-sm text-secondary m-0">
              Confirm below to finish changing your email address. After confirmation, use the new
              email address to sign in. Your previous sessions will be refreshed.
            </p>

            {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

            <div className="ui-flex ui-items-center ui-gap-3 ui-flex-wrap">
              <Button type="button" loading={confirming} onClick={() => void handleConfirm()}>
                Confirm email change
              </Button>
              <Button asChild variant="secondary">
                <Link to="/settings/notifications">Back to account</Link>
              </Button>
            </div>
          </div>
        )}
      </Card>
    </div>
  );
}

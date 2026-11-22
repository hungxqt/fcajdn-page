import { useEffect, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { useAuth } from '../../context/AuthContext';
import { useI18n } from '../../i18n/I18nContext';
import { confirmEmailChange } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { saveSession } from '../../lib/storage';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';

export function EmailChangeConfirmPage() {
  const { user, setUserDirectly } = useAuth();
  const { t } = useI18n();
  const [searchParams, setSearchParams] = useSearchParams();

  // Capture query token once on mount, then strip it from URL so it does not leak via Referer/history.
  const [token] = useState<string>(() => searchParams.get('token')?.trim() ?? '');
  const [confirming, setConfirming] = useState(false);
  const [confirmedEmail, setConfirmedEmail] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useDocumentTitle(
    confirmedEmail ? t('routes.emailChangeSuccess') : t('routes.emailChange'),
  );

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
      saveSession(res.access_token, res.expires_in);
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
          <h1 className="page-title page-title-md">
            {t('me.account.emailChange.confirmSuccessTitle')}
          </h1>
          <Alert tone="success" className="mt-4">
            {t('me.account.emailChange.confirmSuccessPrefix')}{' '}
            <strong>{confirmedEmail}</strong>
            {t('me.account.emailChange.confirmSuccessSuffix')}
          </Alert>
          <div className="mt-5 flex gap-3 flex-wrap">
            <Link to="/me" className="btn btn-primary">
              {t('me.account.emailChange.backToAccountBtn')}
            </Link>
          </div>
        </Card>
      </div>
    );
  }

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title page-title-md">
          {t('me.account.emailChange.confirmPageTitle')}
        </h1>

        {!token ? (
          <>
            <Alert tone="destructive" className="mt-4">
              {t('me.account.emailChange.invalidOrMissingToken')}
            </Alert>
            <div className="mt-5">
              <Link to="/me" className="btn btn-secondary">
                {t('me.account.emailChange.backToAccountBtn')}
              </Link>
            </div>
          </>
        ) : (
          <div className="flex flex-col gap-4 mt-4">
            {user ? (
              <div className="text-sm text-muted">
                <div>
                  {t('me.account.emailChange.accountRowPrefix')}{' '}
                  <strong className="text-primary">{user.name}</strong> ({user.email})
                </div>
                {user.pending_email_change ? (
                  <div className="mt-1">
                    {t('me.account.emailChange.pendingEmailPrefix')}{' '}
                    <strong className="text-primary">
                      {user.pending_email_change.pending_email}
                    </strong>{' '}
                    • {t('me.account.emailChange.expiresAtPrefix')}{' '}
                    <span className="tabular-nums">
                      {formatEventDateTime(user.pending_email_change.expires_at)}
                    </span>
                  </div>
                ) : null}
              </div>
            ) : null}

            <p className="text-sm text-secondary m-0">
              {t('me.account.emailChange.confirmPrompt')}
            </p>

            {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

            <div className="flex items-center gap-3 flex-wrap">
              <Button type="button" loading={confirming} onClick={() => void handleConfirm()}>
                {t('me.account.emailChange.confirmActionBtn')}
              </Button>
              <Link to="/me" className="btn btn-secondary">
                {t('me.account.emailChange.backToAccountBtn')}
              </Link>
            </div>
          </div>
        )}
      </Card>
    </div>
  );
}

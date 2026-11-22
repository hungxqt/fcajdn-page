import { useEffect, useState } from 'react';
import { Link, useLocation, useNavigate } from 'react-router-dom';
import { CheckCircle2, ShieldCheck } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { useAuth } from '../../context/AuthContext';
import { useI18n } from '../../i18n/I18nContext';
import { ApiError, confirmEmailOwnership } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';

export function EmailOwnershipConfirmPage() {
  const { t } = useI18n();
  useDocumentTitle(t('routes.emailOwnership'));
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
        <div className="flex items-center gap-2">
          <ShieldCheck size={20} aria-hidden="true" />
          <h1 className="page-title page-title-sm">
            {t('me.account.emailOwnership.confirmHeading')}
          </h1>
        </div>

        <div className="mt-4 flex flex-col gap-3">
          <div className="text-sm text-muted">
            {t('me.account.emailOwnership.confirmAccountPrefix')}{' '}
            <strong>{user.name}</strong> ({user.email})
          </div>
          <div>
            <Badge tone={alreadyProven || status === 'confirmed' ? 'ink' : 'neutral'}>
              {alreadyProven || status === 'confirmed' ? (
                <>
                  <CheckCircle2 size={13} aria-hidden="true" />
                  <span>{t('me.account.emailOwnership.badgeProven')}</span>
                </>
              ) : (
                <span>{t('me.account.emailOwnership.badgeUnproven')}</span>
              )}
            </Badge>
          </div>
        </div>

        {status === 'confirmed' ? (
          <div className="mt-4 flex flex-col gap-4">
            <Alert tone="success">
              {t('me.account.emailOwnership.confirmSuccessPrefix')}
              {confirmedAt
                ? t('me.account.emailOwnership.confirmSuccessAt', {
                    time: formatEventDateTime(confirmedAt),
                  })
                : ''}.
            </Alert>
            <div>
              <Link to="/me" className="btn btn-primary">
                {t('me.account.emailOwnership.backToAccountBtn')}
              </Link>
            </div>
          </div>
        ) : alreadyProven ? (
          <div className="mt-4 flex flex-col gap-4">
            <Alert tone="info">
              {t('me.account.emailOwnership.alreadyProvenPrefix')}
              {user.email_ownership?.verified_at
                ? ` (${formatEventDateTime(user.email_ownership.verified_at)})`
                : ''}
              .
            </Alert>
            <div>
              <Link to="/me" className="btn btn-primary">
                {t('me.account.emailOwnership.backToAccountBtn')}
              </Link>
            </div>
          </div>
        ) : !token ? (
          <div className="mt-4 flex flex-col gap-4">
            <Alert tone="warning">
              {t('me.account.emailOwnership.missingTokenWarning')}
            </Alert>
            <div>
              <Link to="/me#email-ownership" className="btn btn-outline">
                {t('me.account.emailOwnership.backToAccountBtn')}
              </Link>
            </div>
          </div>
        ) : (
          <div className="mt-4 flex flex-col gap-4">
            {status === 'error' && errorMsg ? (
              <Alert tone="destructive">{errorMsg}</Alert>
            ) : null}

            <p className="text-sm text-muted m-0">
              {t('me.account.emailOwnership.confirmInstructionPrefix')}{' '}
              <strong>{user.email}</strong>{' '}
              {t('me.account.emailOwnership.confirmInstructionSuffix')}
            </p>

            <div className="flex items-center gap-3 flex-wrap">
              <Button
                variant="primary"
                loading={status === 'submitting'}
                onClick={() => void handleConfirm()}
              >
                {t('me.account.emailOwnership.confirmBtn')}
              </Button>
              <Link to="/me" className="btn btn-secondary">
                {t('common.cancel')}
              </Link>
            </div>
          </div>
        )}
      </Card>
    </div>
  );
}

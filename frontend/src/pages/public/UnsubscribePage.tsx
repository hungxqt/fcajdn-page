import { useEffect, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Alert } from '../../components/ui/Alert';
import { Card } from '../../components/ui/Card';
import { useI18n } from '../../i18n/I18nContext';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { UnsubscribeResponse } from '../../types/api';

export function UnsubscribePage() {
  const { t } = useI18n();
  useDocumentTitle(t('routes.unsubscribe'));
  const [searchParams] = useSearchParams();
  const token = searchParams.get('token')?.trim() ?? '';

  const [status, setStatus] = useState<'loading' | 'success' | 'error'>(
    token ? 'loading' : 'error',
  );
  const [result, setResult] = useState<UnsubscribeResponse | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(
    token ? null : t('pub.unsubscribe.missingToken'),
  );

  useEffect(() => {
    if (!token) return;
    let active = true;
    apiFetch<UnsubscribeResponse>('/api/v1/notification-preferences/unsubscribe', {
      method: 'POST',
      body: { token },
      skipAuthRedirect: true,
    })
      .then((res) => {
        if (!active) return;
        setResult(res);
        setStatus('success');
      })
      .catch((err) => {
        if (!active) return;
        setErrorMsg(getFriendlyErrorMessage(err));
        setStatus('error');
      });

    return () => {
      active = false;
    };
  }, [token]);

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title page-title-md">
          {t('pub.unsubscribe.title')}
        </h1>

        {status === 'loading' ? (
          <Alert tone="info" className="mt-4">
            {t('pub.unsubscribe.processing')}
          </Alert>
        ) : null}

        {status === 'success' ? (
          <Alert tone="success" className="mt-4">
            {t('pub.unsubscribe.successPrefix')} <strong>{result?.type ?? 'event_published'}</strong>
            {t('pub.unsubscribe.successSuffix')}
          </Alert>
        ) : null}

        {status === 'error' && errorMsg ? (
          <Alert tone="destructive" className="mt-4">
            {errorMsg}
          </Alert>
        ) : null}

        <div className="flex items-center gap-2 mt-6 flex-wrap">
          <Link to="/events" className="btn btn-primary">
            {t('pub.unsubscribe.viewEventsBtn')}
          </Link>
          <Link to="/settings/notifications" className="btn btn-secondary">
            {t('pub.unsubscribe.managePrefsBtn')}
          </Link>
        </div>
      </Card>
    </div>
  );
}

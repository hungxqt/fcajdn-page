import { useEffect, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { Alert } from '../../components/ui/Alert';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { removeQueryParamFromAddressBar } from '../../lib/redirect';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { UnsubscribeResponse } from '../../types/api';

export function UnsubscribePage() {
  useDocumentTitle('Unsubscribe from notifications');
  const [searchParams] = useSearchParams();
  // Read once: the token is removed from the address bar right after (BUG-12).
  const [token] = useState(() => searchParams.get('token')?.trim() ?? '');

  const [status, setStatus] = useState<'loading' | 'success' | 'error'>(
    token ? 'loading' : 'error',
  );
  const [result, setResult] = useState<UnsubscribeResponse | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(
    token ? null : 'The email unsubscribe link is missing its verification code.',
  );

  useEffect(() => {
    if (!token) return;
    removeQueryParamFromAddressBar('token');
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
        <h1 className="page-title text-2xl!">
          Unsubscribe from notification emails
        </h1>

        {status === 'loading' ? (
          <Alert tone="info" className="mt-4">
            Processing your unsubscribe request…
          </Alert>
        ) : null}

        {status === 'success' ? (
          <Alert tone="success" className="mt-4">
            You have unsubscribed from{' '}
            <strong>
              {result?.type === 'post_event_followup'
                ? 'post-event follow-up'
                : result?.type === 'volunteer_updates'
                  ? 'volunteer shift updates & reminders'
                  : result?.type === 'topic_request_status_changed'
                    ? 'topic bank status update'
                  : (result?.type ?? 'event_published')}
            </strong>{' '}
            notification emails. You can turn them back on at any time in account settings.
          </Alert>
        ) : null}

        {status === 'error' && errorMsg ? (
          <Alert tone="destructive" className="mt-4">
            {errorMsg}
          </Alert>
        ) : null}

        <div className="flex items-center gap-2 mt-6">
          <Link to="/events" className="btn btn-primary">
            Browse events
          </Link>
          <Link to="/settings/notifications" className="btn btn-secondary">
            Manage notification settings
          </Link>
        </div>
      </Card>
    </div>
  );
}

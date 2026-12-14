import { useCallback, useEffect, useRef, useState } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { useAuth } from '../../context/AuthContext';
import { apiFetch, getMyEmailOwnershipPolicy } from '../../lib/api';
import { getFriendlyErrorMessage, getOAuthErrorMessage } from '../../lib/errors';
import type { EmailOwnershipPolicyView, NotificationPreferenceListResponse } from '../../types/api';
import { ScopedNotificationSubscriptionsCard } from '../me/ScopedNotificationSubscriptionsCard';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { LoadingState } from '../ui/Feedback';
import { EmailChangeSection } from './EmailChangeSection';
import { EmailOwnershipSection } from './EmailOwnershipSection';

export function EmailNotificationSettings() {
  const { user } = useAuth();
  const { pathname, search, hash } = useLocation();
  const navigate = useNavigate();
  const [stepUp] = useState(() => {
    const params = new URLSearchParams(search);
    return {
      ready: params.get('step_up') === 'ready',
      action: params.get('action'),
      error: getOAuthErrorMessage(params.get('oauth_error')),
    };
  });
  const [prefs, setPrefs] = useState<NotificationPreferenceListResponse['data'] | null>(null);
  const [prefsLoadError, setPrefsLoadError] = useState<string | null>(null);
  const [prefsAttempt, setPrefsAttempt] = useState(0);
  const [prefsSaving, setPrefsSaving] = useState(false);
  const [prefsMsg, setPrefsMsg] = useState<string | null>(null);
  const [prefsError, setPrefsError] = useState<string | null>(null);

  const [policy, setPolicy] = useState<EmailOwnershipPolicyView | null>(null);
  const [policyLoading, setPolicyLoading] = useState(true);
  const [policyError, setPolicyError] = useState<string | null>(null);
  const policyReqSeqRef = useRef(0);
  const policyControllerRef = useRef<AbortController | null>(null);

  useEffect(() => {
    const params = new URLSearchParams(search);
    if (params.get('step_up') !== 'ready' && !params.has('oauth_error')) return;
    params.delete('step_up');
    params.delete('oauth_error');
    params.delete('action');
    const cleaned = params.toString();
    void navigate({ pathname, search: cleaned ? '?' + cleaned : '', hash }, { replace: true });
  }, [hash, navigate, pathname, search]);

  const loadPolicy = useCallback(async (externalSignal?: AbortSignal) => {
    policyControllerRef.current?.abort();
    const controller = new AbortController();
    policyControllerRef.current = controller;
    const onExternalAbort = () => controller.abort();
    externalSignal?.addEventListener('abort', onExternalAbort, { once: true });

    const reqId = ++policyReqSeqRef.current;
    try {
      await Promise.resolve();
      if (controller.signal.aborted || reqId !== policyReqSeqRef.current) return;

      setPolicyLoading(true);
      setPolicyError(null);
      const res = await getMyEmailOwnershipPolicy(controller.signal);
      if (controller.signal.aborted || reqId !== policyReqSeqRef.current) return;
      setPolicy(res);
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') return;
      if (controller.signal.aborted || reqId !== policyReqSeqRef.current) return;
      setPolicyError(getFriendlyErrorMessage(err));
    } finally {
      externalSignal?.removeEventListener('abort', onExternalAbort);
      if (!controller.signal.aborted && reqId === policyReqSeqRef.current) {
        setPolicyLoading(false);
      }
      if (policyControllerRef.current === controller) {
        policyControllerRef.current = null;
      }
    }
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    void apiFetch<NotificationPreferenceListResponse>('/api/v1/me/notification-preferences', {
      signal: controller.signal,
    }).then((res) => {
      if (!controller.signal.aborted) setPrefs(res.data);
    }).catch((err) => {
      if (!controller.signal.aborted) setPrefsLoadError(getFriendlyErrorMessage(err));
    });
    return () => controller.abort();
  }, [prefsAttempt]);

  const retryPreferences = () => {
    setPrefsLoadError(null);
    setPrefsAttempt((attempt) => attempt + 1);
  };

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadPolicy(controller.signal);
      }
    });
    return () => {
      controller.abort();
    };
  }, [loadPolicy]);

  const handleTogglePreference = async (type: string, nextEnabled: boolean) => {
    setPrefsMsg(null);
    setPrefsError(null);
    setPrefsSaving(true);
    try {
      const res = await apiFetch<NotificationPreferenceListResponse>(
        '/api/v1/me/notification-preferences',
        {
          method: 'PUT',
          body: { preferences: [{ type, email_enabled: nextEnabled }] },
        },
      );
      setPrefs(res.data);
      setPrefsMsg('Email notification preferences saved.');
    } catch (err) {
      setPrefsError(getFriendlyErrorMessage(err));
    } finally {
      setPrefsSaving(false);
    }
  };

  const isOwnershipProven = user?.email_ownership?.status === 'proven';

  return (
    <div className="account-group">
      {stepUp.ready ? (
        <Alert tone="success">
          Google re-authentication succeeded. Submit your email request again to complete it.
        </Alert>
      ) : null}
      <section id="email-settings" aria-labelledby="email-settings-title" className="account-group">
        <h2 id="email-settings-title" className="account-group-title">Email</h2>
        <EmailOwnershipSection
          stepUpError={stepUp.action === 'email_ownership_request' ? stepUp.error : null}
          policy={policy}
          policyLoading={policyLoading}
          policyError={policyError}
          onRetryPolicy={() => void loadPolicy()}
        />
        <EmailChangeSection
          stepUpError={stepUp.action === 'email_change_request' ? stepUp.error : null}
        />
      </section>

      <section id="notifications" aria-labelledby="notifications-title" className="account-group">
        <h2 id="notifications-title" className="account-group-title">Notifications</h2>
        <Card>
          {!isOwnershipProven ? (
            policyError && !policy ? (
              <Alert
                tone="warning"
                className="ui-mb-4"
                action={
                  <Button size="sm" variant="secondary" onClick={() => void loadPolicy()}>
                    Try again
                  </Button>
                }
              >
                Could not load the email ownership policy ({policyError}). If email ownership is
                required for event email, event notifications will not be sent until you verify your
                email ownership.
              </Alert>
            ) : policy ? (
              policy.require_email_ownership_for_event_emails ? (
                <Alert tone="info" className="ui-mb-4">
                  Your email ownership is not verified. The current policy requires verified email
                  ownership for event notifications. Your preference will be saved, but event email
                  will not be sent until you verify email ownership. Your account must also be active
                  and verified.
                </Alert>
              ) : (
                <Alert tone="info" className="ui-mb-4">
                  Admins currently allow event notification email without verified email ownership.
                  Your account must be active and verified, and event notifications must be enabled
                  below.
                </Alert>
              )
            ) : null
          ) : null}
          {prefsError ? (
            <Alert tone="destructive" className="ui-mb-4">
              {prefsError}
            </Alert>
          ) : null}
          {prefsMsg ? (
            <Alert tone="success" className="ui-mb-4">
              {prefsMsg}
            </Alert>
          ) : null}
          {prefsLoadError ? (
            <Alert
              tone="destructive"
              title="Couldn't load notification settings"
              action={<Button size="sm" variant="secondary" onClick={retryPreferences}>Try again</Button>}
            >
              {prefsLoadError}
            </Alert>
          ) : !prefs ? (
            <LoadingState label="Loading notification settings..." />
          ) : prefs.length === 0 ? (
            <p className="text-sm text-subtle ui-m-0">
              No notification preferences are available.
            </p>
          ) : (
            <div className="ui-flex-col ui-gap-3">
              {prefs.map((pref) => (
                <Card
                  compact
                  key={pref.type}
                  className="ui-flex ui-items-center ui-justify-between ui-gap-3 ui-flex-wrap"
                >
                  <div>
                    <div className="font-medium">
                      {pref.type === 'event_published'
                        ? 'New event notifications'
                        : pref.type === 'post_event_followup'
                          ? 'Post-event follow-up emails'
                          : pref.type === 'volunteer_updates'
                            ? 'Volunteer role updates & reminders'
                            : pref.type === 'topic_request_status_changed'
                              ? 'Topic bank status updates'
                              : pref.type}
                    </div>
                    <div className="text-xs text-subtle mt-1">
                      {pref.type === 'post_event_followup'
                        ? pref.email_enabled
                          ? 'On: email me slides, recordings, feedback links, certificates, and recap after completed events'
                          : 'Off'
                        : pref.type === 'volunteer_updates'
                          ? pref.email_enabled
                            ? 'On: email me 24-hour volunteer shift reminders and thank-you confirmations'
                            : 'Off'
                          : pref.type === 'topic_request_status_changed'
                            ? pref.email_enabled
                              ? 'On: email me when a topic I suggested, voted for, or offered to speak on opens for CFP or is scheduled'
                              : 'Off'
                          : pref.email_enabled
                            ? 'On: email me when a new event is published'
                            : 'Off'}
                    </div>
                  </div>
                  <Button
                    variant={pref.email_enabled ? 'outline' : 'primary'}
                    size="sm"
                    disabled={prefsSaving}
                    onClick={() => handleTogglePreference(pref.type, !pref.email_enabled)}
                  >
                    {pref.email_enabled ? 'Turn off' : 'Turn on'}
                  </Button>
                </Card>
              ))}
            </div>
          )}
        </Card>

        <ScopedNotificationSubscriptionsCard />
      </section>
    </div>
  );
}

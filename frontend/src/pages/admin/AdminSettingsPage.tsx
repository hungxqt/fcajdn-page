import { useCallback, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { ShieldAlert, ShieldCheck } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { LoadingState } from '../../components/ui/Feedback';
import { useAuth } from '../../context/AuthContext';
import {
  ApiError,
  getAdminEmailOwnershipSettings,
  updateAdminEmailOwnershipSettings,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { useI18n } from '../../i18n/I18nContext';
import type {
  AdminEmailOwnershipSettingsView,
  EmailOwnershipPolicyKey,
} from '../../types/api';

const SETTING_KEY_TRANSLATION_PATHS: Record<
  EmailOwnershipPolicyKey,
  | 'admin.settings.policies.require_email_ownership_for_password_reset.label'
  | 'admin.settings.policies.require_email_ownership_for_event_emails.label'
  | 'admin.settings.policies.require_mfa_for_admins.label'
> = {
  require_email_ownership_for_password_reset:
    'admin.settings.policies.require_email_ownership_for_password_reset.label',
  require_email_ownership_for_event_emails:
    'admin.settings.policies.require_email_ownership_for_event_emails.label',
  require_mfa_for_admins: 'admin.settings.policies.require_mfa_for_admins.label',
};

export function AdminSettingsPage() {
  const { t } = useI18n();
  useDocumentTitle(t('routes.adminSettings'));
  const { refreshUser } = useAuth();
  const [settings, setSettings] = useState<AdminEmailOwnershipSettingsView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [savingKey, setSavingKey] = useState<EmailOwnershipPolicyKey | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [callerMfaRequired, setCallerMfaRequired] = useState(false);
  const [saveSuccessMsg, setSaveSuccessMsg] = useState<{
    key: EmailOwnershipPolicyKey;
    value: boolean;
  } | null>(null);

  const reqSeqRef = useRef(0);
  const mutationSeqRef = useRef(0);
  const inFlightRef = useRef(false);
  const activeControllerRef = useRef<AbortController | null>(null);

  const loadSettings = useCallback(async (externalSignal?: AbortSignal) => {
    activeControllerRef.current?.abort();
    const controller = new AbortController();
    activeControllerRef.current = controller;

    const onExternalAbort = () => controller.abort();
    externalSignal?.addEventListener('abort', onExternalAbort, { once: true });

    const reqId = ++reqSeqRef.current;
    const mutationAtStart = mutationSeqRef.current;

    try {
      await Promise.resolve();
      if (controller.signal.aborted || reqId !== reqSeqRef.current) return;

      setLoading(true);
      setLoadError(null);

      const res = await getAdminEmailOwnershipSettings(controller.signal);
      if (
        controller.signal.aborted ||
        reqId !== reqSeqRef.current ||
        mutationAtStart !== mutationSeqRef.current
      ) {
        return;
      }
      setSettings(res);
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') return;
      if (
        controller.signal.aborted ||
        reqId !== reqSeqRef.current ||
        mutationAtStart !== mutationSeqRef.current
      ) {
        return;
      }
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      externalSignal?.removeEventListener('abort', onExternalAbort);
      if (!controller.signal.aborted && reqId === reqSeqRef.current) {
        setLoading(false);
      }
      if (activeControllerRef.current === controller) {
        activeControllerRef.current = null;
      }
    }
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadSettings(controller.signal);
      }
    });
    return () => {
      controller.abort();
    };
  }, [loadSettings]);

  const handleToggle = async (key: EmailOwnershipPolicyKey) => {
    if (!settings || inFlightRef.current) return;

    inFlightRef.current = true;
    setSavingKey(key);
    setSaveError(null);
    setCallerMfaRequired(false);
    setSaveSuccessMsg(null);

    const nextValue = !settings[key];
    try {
      const updated = await updateAdminEmailOwnershipSettings({ [key]: nextValue });
      mutationSeqRef.current += 1;
      setSettings(updated);
      setSaveSuccessMsg({ key, value: Boolean(updated[key]) });
    } catch (err) {
      if (err instanceof ApiError && err.code === 'caller_mfa_required_first') {
        setCallerMfaRequired(true);
      } else {
        setSaveError(getFriendlyErrorMessage(err));
      }
      if (err instanceof ApiError && err.status === 403) {
        await refreshUser().catch(() => {});
      }
    } finally {
      inFlightRef.current = false;
      setSavingKey(null);
    }
  };

  if (loading && !settings) {
    return <LoadingState label={t('admin.settings.loading')} />;
  }

  if (!settings) {
    return (
      <div className="flex flex-col gap-5">
        <div>
          <h1 className="page-title">{t('admin.settings.pageTitle')}</h1>
          <p className="page-subtitle">{t('admin.settings.errorSubtitle')}</p>
        </div>
        <Alert
          tone="destructive"
          title={t('admin.settings.loadErrorTitle')}
          action={
            <Button size="sm" variant="secondary" onClick={() => void loadSettings()}>
              {t('common.retry')}
            </Button>
          }
        >
          {loadError ?? t('admin.settings.loadErrorFallback')}
        </Alert>
      </div>
    );
  }

  const getSettingLabel = (key: EmailOwnershipPolicyKey | string) =>
    key in SETTING_KEY_TRANSLATION_PATHS
      ? t(SETTING_KEY_TRANSLATION_PATHS[key as EmailOwnershipPolicyKey])
      : key;

  const formatToggleTransition = (oldValue: boolean, newValue: boolean) =>
    `${oldValue ? t('admin.settings.statusEnabled') : t('admin.settings.statusDisabled')} → ${
      newValue ? t('admin.settings.statusEnabled') : t('admin.settings.statusDisabled')
    }`;

  const resetRequired = settings.require_email_ownership_for_password_reset;
  const eventEmailsRequired = settings.require_email_ownership_for_event_emails;
  const adminMfaRequired = Boolean(settings.require_mfa_for_admins);
  const isSavingReset = savingKey === 'require_email_ownership_for_password_reset';
  const isSavingEventEmails = savingKey === 'require_email_ownership_for_event_emails';
  const isSavingAdminMfa = savingKey === 'require_mfa_for_admins';

  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1 className="page-title">{t('admin.settings.pageTitle')}</h1>
          <p className="page-subtitle">{t('admin.settings.pageSubtitle')}</p>
        </div>
        {settings.updated_at ? (
          <div className="text-xs text-muted tabular-nums">
            {t('admin.settings.lastUpdatedLabel')}{' '}
            <strong>{formatEventDateTime(settings.updated_at)}</strong>
          </div>
        ) : null}
      </div>

      {callerMfaRequired ? (
        <Alert tone="warning" title={t('admin.settings.callerMfaTitle')}>
          <div className="flex flex-wrap items-center justify-between gap-3">
            <span>{t('admin.settings.callerMfaBody')}</span>
            <Link to="/me#mfa-security" className="btn btn-secondary btn-sm">
              {t('admin.settings.setupMfaLink')}
            </Link>
          </div>
        </Alert>
      ) : null}
      {saveError ? (
        <Alert tone="destructive" title={t('admin.settings.saveErrorTitle')}>
          {saveError}
        </Alert>
      ) : null}
      {saveSuccessMsg ? (
        <Alert tone="success">
          {t('admin.settings.updatedMsg', {
            label: getSettingLabel(saveSuccessMsg.key),
            state: saveSuccessMsg.value
              ? t('admin.settings.statusEnabled')
              : t('admin.settings.statusDisabled'),
          })}
        </Alert>
      ) : null}

      <Card>
        <div className="flex items-start justify-between gap-4">
          <div className="flex flex-col gap-2 flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <h2
                id="setting-password-reset-label"
                className="section-title m-0"
              >
                {t('admin.settings.policies.require_email_ownership_for_password_reset.label')}
              </h2>
              <Badge tone={resetRequired ? 'ink' : 'neutral'}>
                {resetRequired ? (
                  <ShieldCheck size={13} aria-hidden="true" />
                ) : (
                  <ShieldAlert size={13} aria-hidden="true" />
                )}
                <span>
                  {resetRequired
                    ? t('admin.settings.statusEnabled')
                    : t('admin.settings.statusDisabled')}
                </span>
              </Badge>
              {isSavingReset ? (
                <span className="text-xs text-muted" role="status">
                  {t('admin.settings.savingStatus')}
                </span>
              ) : null}
            </div>

            <p id="setting-password-reset-desc" className="text-sm text-muted m-0">
              <strong>{t('admin.settings.whenOnLabel')}</strong>{' '}
              {t('admin.settings.policies.require_email_ownership_for_password_reset.onDesc')}{' '}
              <strong>{t('admin.settings.whenOffLabel')}</strong>{' '}
              {t('admin.settings.policies.require_email_ownership_for_password_reset.offDesc')}
            </p>
          </div>

          <button
            type="button"
            role="switch"
            className="switch-control"
            aria-checked={resetRequired}
            aria-labelledby="setting-password-reset-label"
            aria-describedby="setting-password-reset-desc"
            aria-busy={isSavingReset || undefined}
            disabled={savingKey !== null}
            onClick={() => void handleToggle('require_email_ownership_for_password_reset')}
          >
            <span className="switch-thumb" aria-hidden="true" />
          </button>
        </div>

        <Alert
          tone={resetRequired ? 'info' : 'warning'}
          title={
            resetRequired
              ? t('admin.settings.pwdWarningOnTitle')
              : t('admin.settings.pwdWarningOffTitle')
          }
          className="mt-4"
        >
          {t('admin.settings.pwdWarningBefore')}
          <strong>{t('admin.settings.pwdWarningStrong')}</strong>.
        </Alert>
      </Card>

      <Card>
        <div className="flex items-start justify-between gap-4">
          <div className="flex flex-col gap-2 flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <h2
                id="setting-event-emails-label"
                className="section-title m-0"
              >
                {t('admin.settings.policies.require_email_ownership_for_event_emails.label')}
              </h2>
              <Badge tone={eventEmailsRequired ? 'ink' : 'neutral'}>
                {eventEmailsRequired ? (
                  <ShieldCheck size={13} aria-hidden="true" />
                ) : (
                  <ShieldAlert size={13} aria-hidden="true" />
                )}
                <span>
                  {eventEmailsRequired
                    ? t('admin.settings.statusEnabled')
                    : t('admin.settings.statusDisabled')}
                </span>
              </Badge>
              {isSavingEventEmails ? (
                <span className="text-xs text-muted" role="status">
                  {t('admin.settings.savingStatus')}
                </span>
              ) : null}
            </div>

            <p id="setting-event-emails-desc" className="text-sm text-muted m-0">
              <strong>{t('admin.settings.whenOnLabel')}</strong>{' '}
              {t('admin.settings.policies.require_email_ownership_for_event_emails.onDesc')}{' '}
              <strong>{t('admin.settings.whenOffLabel')}</strong>{' '}
              {t('admin.settings.policies.require_email_ownership_for_event_emails.offDesc')}
            </p>
          </div>

          <button
            type="button"
            role="switch"
            className="switch-control"
            aria-checked={eventEmailsRequired}
            aria-labelledby="setting-event-emails-label"
            aria-describedby="setting-event-emails-desc"
            aria-busy={isSavingEventEmails || undefined}
            disabled={savingKey !== null}
            onClick={() => void handleToggle('require_email_ownership_for_event_emails')}
          >
            <span className="switch-thumb" aria-hidden="true" />
          </button>
        </div>
      </Card>

      <Card>
        <div className="flex items-start justify-between gap-4">
          <div className="flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <h2 id="setting-admin-mfa-label" className="section-title m-0">
                {t('admin.settings.policies.require_mfa_for_admins.label')}
              </h2>
              <Badge tone={adminMfaRequired ? 'ink' : 'neutral'}>
                {adminMfaRequired ? (
                  <ShieldCheck size={13} aria-hidden="true" />
                ) : (
                  <ShieldAlert size={13} aria-hidden="true" />
                )}
                {adminMfaRequired
                  ? t('admin.settings.statusEnabled')
                  : t('admin.settings.statusDisabled')}
              </Badge>
            </div>
            <p id="setting-admin-mfa-desc" className="text-sm text-muted mt-2 mb-0">
              {t('admin.settings.policies.require_mfa_for_admins.description')}
            </p>
          </div>

          <button
            type="button"
            role="switch"
            className="switch-control"
            aria-checked={adminMfaRequired}
            aria-labelledby="setting-admin-mfa-label"
            aria-describedby="setting-admin-mfa-desc"
            aria-busy={isSavingAdminMfa || undefined}
            disabled={savingKey !== null}
            onClick={() => void handleToggle('require_mfa_for_admins')}
          >
            <span className="switch-thumb" aria-hidden="true" />
          </button>
        </div>
      </Card>

      {settings.recent_audits.length > 0 ? (
        <Card>
          <h2 className="section-title">{t('admin.settings.recentAuditsHeading')}</h2>
          <div className="table-wrap" tabIndex={0} role="region" aria-label={t('tables.regions.settingsAudits')}>
            <table className="table table-responsive-cards">
              <thead>
                <tr>
                  <th scope="col">{t('tables.cols.setting')}</th>
                  <th scope="col">{t('tables.cols.change')}</th>
                  <th scope="col">{t('tables.cols.actor')}</th>
                  <th scope="col">{t('tables.cols.time')}</th>
                </tr>
              </thead>
              <tbody>
                {settings.recent_audits.map((audit) => (
                  <tr key={audit.id}>
                    <td data-label={t('tables.cols.setting')} className="font-medium">
                      {getSettingLabel(audit.setting_key)}
                    </td>
                    <td data-label={t('tables.cols.change')}>{formatToggleTransition(audit.old_value, audit.new_value)}</td>
                    <td data-label={t('tables.cols.actor')}>
                      {audit.actor_name || audit.actor_email ? (
                        <div>
                          {audit.actor_name ? (
                            <div className="font-medium">{audit.actor_name}</div>
                          ) : null}
                          {audit.actor_email ? (
                            <div className="text-xs text-subtle">{audit.actor_email}</div>
                          ) : null}
                        </div>
                      ) : (
                        <span className="text-xs text-subtle tabular-nums font-mono">
                          {audit.actor_user_id}
                        </span>
                      )}
                    </td>
                    <td data-label={t('tables.cols.time')} className="tabular-nums text-xs text-muted">
                      {formatEventDateTime(audit.created_at)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Card>
      ) : null}
    </div>
  );
}

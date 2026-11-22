import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { AvatarEditor } from '../../components/account/AvatarEditor';
import { DeactivateAccountSection } from '../../components/account/DeactivateAccountSection';
import { EmailChangeSection } from '../../components/account/EmailChangeSection';
import { EmailOwnershipSection } from '../../components/account/EmailOwnershipSection';
import { SpeakerProfileCard } from '../../components/account/SpeakerProfileCard';
import { TotpMfaSection } from '../../components/account/TotpMfaSection';
import { Badge, Card } from '../../components/ui/Card';
import { TextInput } from '../../components/ui/FormFields';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { Modal } from '../../components/ui/Modal';
import { LoadingState } from '../../components/ui/Feedback';
import { UserAvatar } from '../../components/ui/UserAvatar';
import { useAuth } from '../../context/AuthContext';
import { useI18n } from '../../i18n/I18nContext';
import { apiFetch, getMyEmailOwnershipPolicy } from '../../lib/api';
import { saveSession } from '../../lib/storage';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validateName, validatePassword } from '../../lib/validation';
import type {
  EmailOwnershipPolicyView,
  LoginResponse,
  NotificationPreferenceListResponse,
  NotificationPreferenceView,
  UserView,
} from '../../types/api';

export function AccountPage() {
  const { user, setUserDirectly, logoutAll } = useAuth();
  const { t } = useI18n();
  const navigate = useNavigate();
  const location = useLocation();

  useDocumentTitle(
    location.pathname === '/settings/notifications'
      ? t('routes.notificationSettings')
      : t('routes.account'),
  );

  useEffect(() => {
    if (location.hash === '#mfa-security') {
      document.getElementById('mfa-security')?.scrollIntoView?.({ behavior: 'smooth' });
    }
  }, [location.hash]);

  const [name, setName] = useState(() => user?.name ?? '');
  const [nameSaving, setNameSaving] = useState(false);
  const [nameMsg, setNameMsg] = useState<string | null>(null);
  const [nameError, setNameError] = useState<string | null>(null);

  const [currentPassword, setCurrentPassword] = useState('');
  const [newPassword, setNewPassword] = useState('');
  const [pwSaving, setPwSaving] = useState(false);
  const [pwMsg, setPwMsg] = useState<string | null>(null);
  const [pwError, setPwError] = useState<string | null>(null);
  const [pwFieldErrors, setPwFieldErrors] = useState<Record<string, string>>({});

  const [prefs, setPrefs] = useState<NotificationPreferenceView[]>([]);
  const [prefsLoading, setPrefsLoading] = useState(true);
  const [prefsSaving, setPrefsSaving] = useState(false);
  const [prefsMsg, setPrefsMsg] = useState<string | null>(null);
  const [prefsError, setPrefsError] = useState<string | null>(null);

  const [policy, setPolicy] = useState<EmailOwnershipPolicyView | null>(null);
  const [policyLoading, setPolicyLoading] = useState(true);
  const [policyError, setPolicyError] = useState<string | null>(null);
  const policyReqSeqRef = useRef(0);
  const policyControllerRef = useRef<AbortController | null>(null);

  const [logoutAllOpen, setLogoutAllOpen] = useState(false);
  const [loggingOutAll, setLoggingOutAll] = useState(false);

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
    let active = true;
    apiFetch<NotificationPreferenceListResponse>('/api/v1/me/notification-preferences')
      .then((res) => {
        if (active) setPrefs(res.data);
      })
      .catch((err) => {
        if (active) setPrefsError(getFriendlyErrorMessage(err));
      })
      .finally(() => {
        if (active) setPrefsLoading(false);
      });
    return () => {
      active = false;
    };
  }, []);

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

  const handleSaveName = async (e: FormEvent) => {
    e.preventDefault();
    setNameMsg(null);
    const err = validateName(name);
    if (err) {
      setNameError(err);
      return;
    }
    setNameError(null);
    setNameSaving(true);
    try {
      const updated = await apiFetch<UserView>('/api/v1/me', {
        method: 'PATCH',
        body: { name: name.trim() },
      });
      setUserDirectly(updated);
      setNameMsg(t('me.account.displayNameSaved'));
    } catch (apiErr) {
      setNameError(getFriendlyErrorMessage(apiErr));
    } finally {
      setNameSaving(false);
    }
  };

  const handleChangePassword = async (e: FormEvent) => {
    e.preventDefault();
    setPwMsg(null);
    setPwError(null);
    const errs: Record<string, string> = {};
    if (!currentPassword) errs.current_password = t('me.account.currentPasswordRequired');
    const newPwErr = validatePassword(newPassword);
    if (newPwErr) errs.new_password = newPwErr;
    setPwFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    setPwSaving(true);
    try {
      const res = await apiFetch<LoginResponse>('/api/v1/me/password', {
        method: 'POST',
        body: { current_password: currentPassword, new_password: newPassword },
      });
      saveSession(res.access_token, res.expires_in);
      setUserDirectly(res.user);
      setCurrentPassword('');
      setNewPassword('');
      setPwMsg(t('me.account.passwordChangedSuccess'));
    } catch (apiErr) {
      setPwFieldErrors(extractFieldErrors(apiErr));
      setPwError(getFriendlyErrorMessage(apiErr));
    } finally {
      setPwSaving(false);
    }
  };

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
      setPrefsMsg(t('me.account.notificationsSaved'));
    } catch (err) {
      setPrefsError(getFriendlyErrorMessage(err));
    } finally {
      setPrefsSaving(false);
    }
  };

  const handleLogoutAll = async () => {
    setLoggingOutAll(true);
    await logoutAll();
    navigate('/login');
  };

  if (!user) return null;

  const isAccountVerified =
    user.verification?.status === 'verified' || user.email_verified;
  const verificationMethodLabel =
    user.verification?.method === 'admin_manual'
      ? t('me.account.verifyAdminManual')
      : user.verification?.method === 'email_link'
        ? t('me.account.verifyEmailLink')
        : null;
  const isOwnershipProven = user.email_ownership?.status === 'proven';

  return (
    <div className="flex flex-col gap-6 page-container-820">
      <div className="page-header mb-0">
        <div>
          <h1 className="page-title">{t('me.account.pageTitle')}</h1>
          <p className="page-subtitle">{t('me.account.pageSubtitle')}</p>
        </div>
      </div>

      <Card>
        <div className="flex items-center justify-between gap-3 flex-wrap">
          <div className="flex items-center gap-3">
            <UserAvatar
              avatar={user.avatar ?? null}
              name={user.name}
              userId={user.id}
              size={40}
              decorative
            />
            <div>
              <div className="font-semibold text-base-strong">
                {user.name}
              </div>
              <div className="text-sm text-muted mt-1">{user.email}</div>
            </div>
          </div>
          <div className="flex items-center gap-2 flex-wrap">
            <Badge tone={user.role === 'admin' ? 'ink' : 'neutral'}>
              {user.role === 'admin' ? t('me.account.roleAdmin') : t('me.account.roleMember')}
            </Badge>
            <Badge tone={isAccountVerified ? 'outline' : 'neutral'}>
              {isAccountVerified
                ? verificationMethodLabel
                  ? t('me.account.verifiedWithMethod', { method: verificationMethodLabel })
                  : t('me.account.verified')
                : t('me.account.unverified')}
            </Badge>
            <Badge tone={isOwnershipProven ? 'ink' : 'neutral'}>
              {isOwnershipProven
                ? t('me.account.ownershipProvenBadge')
                : t('me.account.ownershipUnprovenBadge')}
            </Badge>
          </div>
        </div>
        <div className="text-xs text-subtle mt-3">
          {t('me.account.joinedAt', { time: formatEventDateTime(user.created_at) })}
        </div>
      </Card>

      <AvatarEditor />

      <EmailOwnershipSection
        policy={policy}
        policyLoading={policyLoading}
        policyError={policyError}
        onRetryPolicy={() => void loadPolicy()}
      />

      <TotpMfaSection />

      <EmailChangeSection />

      <Card>
        <h2 className="section-title">{t('me.account.displayNameTitle')}</h2>
        <form className="form-stack" onSubmit={handleSaveName} noValidate>
          {nameMsg ? <Alert tone="success">{nameMsg}</Alert> : null}
          <TextInput
            id="profile-name"
            label={t('me.account.displayNameLabel')}
            required
            value={name}
            onChange={(e) => setName(e.target.value)}
            error={nameError ?? undefined}
          />
          <div className="flex justify-end">
            <Button type="submit" loading={nameSaving}>
              {t('me.account.saveChanges')}
            </Button>
          </div>
        </form>
      </Card>

      <SpeakerProfileCard
        key={user?.id ?? 'anon'}
        user={user}
        onUserUpdated={setUserDirectly}
      />

      <Card id="notifications">
        <h2 className="section-title">{t('me.account.notificationsTitle')}</h2>
        {!isOwnershipProven ? (
          policyError && !policy ? (
            <Alert
              tone="warning"
              className="mb-4"
              action={
                <Button size="sm" variant="secondary" onClick={() => void loadPolicy()}>
                  {t('common.retry')}
                </Button>
              }
            >
              {t('me.account.notificationsPolicyLoadWarning', { error: policyError })}
            </Alert>
          ) : policy ? (
            policy.require_email_ownership_for_event_emails ? (
              <Alert tone="info" className="mb-4">
                {t('me.account.notificationsPolicyRequired')}
              </Alert>
            ) : (
              <Alert tone="info" className="mb-4">
                {t('me.account.notificationsPolicyOptional')}
              </Alert>
            )
          ) : null
        ) : null}
        {prefsError ? (
          <Alert tone="destructive" className="mb-4">
            {prefsError}
          </Alert>
        ) : null}
        {prefsMsg ? (
          <Alert tone="success" className="mb-4">
            {prefsMsg}
          </Alert>
        ) : null}
        {prefsLoading ? (
          <LoadingState label={t('me.account.notificationsLoading')} />
        ) : prefs.length === 0 ? (
          <p className="text-sm text-subtle m-0">
            {t('me.account.notificationsEmpty')}
          </p>
        ) : (
          <div className="flex flex-col gap-3">
            {prefs.map((pref) => (
              <div
                key={pref.type}
                className="card card-compact flex items-center justify-between gap-3 flex-wrap"
              >
                <div>
                  <div className="font-medium">
                    {pref.type === 'event_published'
                      ? t('me.account.prefEventPublishedLabel')
                      : pref.type}
                  </div>
                  <div className="text-xs text-subtle mt-1">
                    {pref.email_enabled
                      ? t('me.account.prefEnabledDesc')
                      : t('me.account.prefDisabledDesc')}
                  </div>
                </div>
                <Button
                  variant={pref.email_enabled ? 'outline' : 'primary'}
                  size="sm"
                  disabled={prefsSaving}
                  onClick={() => handleTogglePreference(pref.type, !pref.email_enabled)}
                >
                  {pref.email_enabled
                    ? t('me.account.prefTurnOff')
                    : t('me.account.prefTurnOn')}
                </Button>
              </div>
            ))}
          </div>
        )}
      </Card>

      <Card>
        <h2 className="section-title">{t('me.account.passwordTitle')}</h2>
        <form className="form-stack" onSubmit={handleChangePassword} noValidate>
          {pwMsg ? <Alert tone="success">{pwMsg}</Alert> : null}
          {pwError ? <Alert tone="destructive">{pwError}</Alert> : null}

          <TextInput
            id="current-password"
            type="password"
            autoComplete="current-password"
            label={t('me.account.currentPasswordLabel')}
            required
            value={currentPassword}
            onChange={(e) => setCurrentPassword(e.target.value)}
            error={pwFieldErrors.current_password}
          />

          <TextInput
            id="new-password"
            type="password"
            autoComplete="new-password"
            label={t('me.account.newPasswordLabel')}
            required
            value={newPassword}
            onChange={(e) => setNewPassword(e.target.value)}
            error={pwFieldErrors.new_password}
            hint={t('me.account.newPasswordHint')}
          />

          <div className="flex justify-end">
            <Button type="submit" loading={pwSaving}>
              {t('me.account.updatePasswordBtn')}
            </Button>
          </div>
        </form>
      </Card>

      <Card>
        <div className="flex items-center justify-between gap-4 flex-wrap">
          <div>
            <h2 className="section-title heading-compact">
              {t('me.account.sessionsTitle')}
            </h2>
            <p className="text-sm text-muted m-0">
              {t('me.account.sessionsDesc')}
            </p>
          </div>
          <Button variant="destructive-outline" onClick={() => setLogoutAllOpen(true)}>
            {t('me.account.logoutAllBtn')}
          </Button>
        </div>
      </Card>

      <DeactivateAccountSection />

      <Modal
        open={logoutAllOpen}
        title={t('me.account.logoutAllModalTitle')}
        onClose={() => !loggingOutAll && setLogoutAllOpen(false)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setLogoutAllOpen(false)}
              disabled={loggingOutAll}
            >
              {t('common.cancel')}
            </Button>
            <Button variant="destructive" loading={loggingOutAll} onClick={handleLogoutAll}>
              {t('me.account.logoutAllConfirmBtn')}
            </Button>
          </>
        }
      >
        <p className="text-muted m-0">
          {t('me.account.logoutAllBody')}
        </p>
      </Modal>
    </div>
  );
}

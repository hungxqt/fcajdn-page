import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { useLocation, useNavigate, useSearchParams } from 'react-router-dom';
import { AccountFrame } from '../../components/me/AccountFrame';
import { MyAccountSecurityExtensions } from '../../components/me/MyAccountSecurityExtensions';
import { ScopedNotificationSubscriptionsCard } from '../../components/me/ScopedNotificationSubscriptionsCard';
import { StatusPill } from '../../components/ui/StatusPill';
import { ApplicantProfileSection } from '../../components/account/ApplicantProfileSection';
import { AvatarEditor } from '../../components/account/AvatarEditor';
import { DeactivateAccountSection } from '../../components/account/DeactivateAccountSection';
import { EmailChangeSection } from '../../components/account/EmailChangeSection';
import { EmailOwnershipSection } from '../../components/account/EmailOwnershipSection';
import { SecurityMethodsSection } from '../../components/account/SecurityMethodsSection';
import { SpeakerProfileCard } from '../../components/account/SpeakerProfileCard';
import { TotpMfaSection } from '../../components/account/TotpMfaSection';
import { Card } from '../../components/ui/Card';
import { TextInput } from '../../components/ui/FormFields';
import { PasswordField } from '../../components/ui/PasswordField';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { Modal } from '../../components/ui/Modal';
import { LoadingState } from '../../components/ui/Feedback';
import { UserAvatar } from '../../components/ui/UserAvatar';
import { useAuth } from '../../context/AuthContext';
import { apiFetch, getMyEmailOwnershipPolicy } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validateName, validatePassword } from '../../lib/validation';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import type {
  EmailOwnershipPolicyView,
  LoginResponse,
  NotificationPreferenceListResponse,
  NotificationPreferenceView,
  UserView,
} from '../../types/api';

export function AccountPage() {
  const { user, setUserDirectly, logoutAll } = useAuth();
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();
  const { hash } = useLocation();
  const hasUser = Boolean(user);

  useDocumentTitle('Account settings');

  useEffect(() => {
    if (hash && hasUser) document.getElementById(hash.slice(1))?.scrollIntoView?.({ block: 'start' });
  }, [hash, hasUser]);

  const [name, setName] = useState(() => user?.name ?? '');
  const [nameSaving, setNameSaving] = useState(false);
  const [nameMsg, setNameMsg] = useState<string | null>(null);
  const [nameError, setNameError] = useState<string | null>(null);

  const [currentPassword, setCurrentPassword] = useState('');
  const [newPassword, setNewPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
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
  const [applicantProfileDirty, setApplicantProfileDirty] = useState(false);
  const [speakerProfileDirty, setSpeakerProfileDirty] = useState(false);

  const accountDirty = Boolean(
    user &&
      (name !== user.name ||
        currentPassword !== '' ||
        newPassword !== '' ||
        confirmPassword !== '' ||
        applicantProfileDirty ||
        speakerProfileDirty),
  );
  const { dialog: unsavedDialog, bypassNextNavigation } = useUnsavedChangesGuard(
    accountDirty && !loggingOutAll,
  );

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
      setNameMsg('Display name updated.');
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
    if (!currentPassword) errs.current_password = 'Enter your current password.';
    const newPwErr = validatePassword(newPassword);
    if (newPwErr) errs.new_password = newPwErr;
    if (!confirmPassword) errs.confirm_password = 'Enter the new password again.';
    else if (confirmPassword !== newPassword) errs.confirm_password = 'The passwords do not match.';
    setPwFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    setPwSaving(true);
    try {
      const res = await apiFetch<LoginResponse>('/api/v1/me/password', {
        method: 'POST',
        body: { current_password: currentPassword, new_password: newPassword },
      });
      setUserDirectly(res.user);
      setCurrentPassword('');
      setNewPassword('');
      setConfirmPassword('');
      setPwMsg('Password changed. Your previous sessions have been revoked.');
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
      setPrefsMsg('Email notification preferences saved.');
    } catch (err) {
      setPrefsError(getFriendlyErrorMessage(err));
    } finally {
      setPrefsSaving(false);
    }
  };

  const handleLogoutAll = async () => {
    setLoggingOutAll(true);
    bypassNextNavigation();
    await logoutAll();
    navigate('/login');
  };

  if (!user) return null;

  const isAccountVerified =
    user.verification?.status === 'verified' || user.email_verified;
  const isOwnershipProven = user.email_ownership?.status === 'proven';

  return (
    <AccountFrame>
      <div className="ui-flex ui-flex-col ui-gap-6">
      <header>
        <h1 className="ui-m-0 text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">Profile</h1>
      </header>

      <div className="grid grid-cols-1 ui-gap-6 lg:grid-cols-12">
      <aside className="account-summary lg:col-span-4" aria-label="Account summary">
        <Card>
          <div className="ui-flex ui-flex-col ui-items-center ui-gap-3 text-center">
            <UserAvatar avatar={user.avatar ?? null} name={user.name} userId={user.id} size={96} decorative />
            <div className="min-w-0">
              <div className="text-xl font-semibold leading-heading tracking-heading text-text-strong break-words">{user.name}</div>
              <div className="text-sm text-text-muted break-words">{user.email}</div>
            </div>
            <div className="ui-flex ui-flex-wrap ui-justify-center ui-gap-2">
              <StatusPill tone={user.role === 'admin' ? 'info' : 'done'}>{user.role === 'admin' ? 'Admin' : 'Member'}</StatusPill>
              <StatusPill tone={isAccountVerified ? 'success' : 'warning'}>{isAccountVerified ? 'Verified' : 'Not verified'}</StatusPill>
              <StatusPill tone={isOwnershipProven ? 'success' : 'warning'}>{isOwnershipProven ? 'Email confirmed' : 'Email not confirmed'}</StatusPill>
            </div>
            <div className="text-xs text-text-muted tabular-nums">Joined {formatEventDateTime(user.created_at)}</div>
          </div>
        </Card>
        <nav aria-label="Profile sections" className="account-summary-links">
          <a href="#profile-details">Profile details</a>
          <a href="#email-settings">Email</a>
          <a href="#notifications">Notifications</a>
          <a href="#security">Security</a>
        </nav>
      </aside>

      <div className="ui-flex ui-flex-col ui-gap-6 min-w-0 lg:col-span-8">
      <section id="profile-details" aria-labelledby="profile-details-title" className="account-group">
        <h2 id="profile-details-title" className="account-group-title">Profile details</h2>
      <Card>
        <h3 className="section-title">Display name</h3>
        <form className="ui-flex ui-flex-col ui-gap-4" onSubmit={handleSaveName} noValidate>
          {nameMsg ? <Alert tone="success">{nameMsg}</Alert> : null}
          <TextInput
            id="profile-name"
            label="Full name"
            required
            value={name}
            onChange={(e) => setName(e.target.value)}
            error={nameError ?? undefined}
          />
          <div className="ui-flex ui-justify-end">
            <Button type="submit" loading={nameSaving}>
              Save changes
            </Button>
          </div>
        </form>
      </Card>
      <ApplicantProfileSection
        incomplete={searchParams.get('incomplete') === '1'}
        next={searchParams.get('next')}
        onDirtyChange={setApplicantProfileDirty}
      />
      <AvatarEditor />
      <SpeakerProfileCard
        key={user?.id ?? 'anon'}
        user={user}
        onUserUpdated={setUserDirectly}
        onDirtyChange={setSpeakerProfileDirty}
      />
      </section>

      <section id="email-settings" aria-labelledby="email-settings-title" className="account-group">
        <h2 id="email-settings-title" className="account-group-title">Email</h2>

      <EmailOwnershipSection
        policy={policy}
        policyLoading={policyLoading}
        policyError={policyError}
        onRetryPolicy={() => void loadPolicy()}
      />

      <EmailChangeSection />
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
        {prefsLoading ? (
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
                      : pref.type}
                  </div>
                  <div className="text-xs text-subtle mt-1">
                    {pref.email_enabled ? 'On: email me when a new event is published' : 'Off'}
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

      <section id="security" aria-labelledby="security-title" className="account-group">
        <h2 id="security-title" className="account-group-title">Security</h2>
      <SecurityMethodsSection />
      <TotpMfaSection />
      <MyAccountSecurityExtensions />
      {user.has_password ? (
      <Card>
        <h3 className="section-title">Change password</h3>
        <form className="ui-flex ui-flex-col ui-gap-4" onSubmit={handleChangePassword} noValidate>
          {pwMsg ? <Alert tone="success">{pwMsg}</Alert> : null}
          {pwError ? <Alert tone="destructive">{pwError}</Alert> : null}

          <PasswordField
            id="current-password"
            autoComplete="current-password"
            label="Current password"
            required
            value={currentPassword}
            onChange={(e) => setCurrentPassword(e.target.value)}
            error={pwFieldErrors.current_password}
          />

          <PasswordField
            id="new-password"
            autoComplete="new-password"
            label="New password"
            required
            value={newPassword}
            onChange={(e) => setNewPassword(e.target.value)}
            error={pwFieldErrors.new_password}
            hint="At least 12 characters."
          />

          <PasswordField
            id="confirm-new-password"
            autoComplete="new-password"
            label="Confirm new password"
            required
            value={confirmPassword}
            onChange={(e) => setConfirmPassword(e.target.value)}
            error={pwFieldErrors.confirm_password}
          />

          <div className="ui-flex ui-justify-end">
            <Button type="submit" loading={pwSaving}>
              Update password
            </Button>
          </div>
        </form>
      </Card>
      ) : null}

      <Card>
        <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 ui-flex-wrap">
          <div>
            <h3 className="section-title [margin-bottom:var(--spacing-0-5)]">
              Signed-in devices
            </h3>
            <p className="text-sm text-muted ui-m-0">
              Revoke every active access token on all other devices.
            </p>
          </div>
          <Button variant="destructive-outline" onClick={() => setLogoutAllOpen(true)}>
            Sign out all devices
          </Button>
        </div>
      </Card>

      <DeactivateAccountSection />
      </section>
      </div>
      </div>

      <Modal
        open={logoutAllOpen}
        title="Sign out of all devices"
        onClose={() => !loggingOutAll && setLogoutAllOpen(false)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setLogoutAllOpen(false)}
              disabled={loggingOutAll}
            >
              Cancel
            </Button>
            <Button variant="destructive" loading={loggingOutAll} onClick={handleLogoutAll}>
              Confirm sign out
            </Button>
          </>
        }
      >
        <p className="text-muted ui-m-0">
          All current sign-in tokens will be invalidated immediately, and you will need to sign in again.
        </p>
      </Modal>
      {unsavedDialog}
      </div>
    </AccountFrame>
  );
}

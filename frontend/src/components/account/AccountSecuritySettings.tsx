import { useState, type FormEvent } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { useAuth } from '../../context/AuthContext';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { validatePassword } from '../../lib/validation';
import type { LoginResponse } from '../../types/api';
import { MyAccountSecurityExtensions } from '../me/MyAccountSecurityExtensions';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Modal } from '../ui/Modal';
import { PasswordField } from '../ui/PasswordField';
import { DeactivateAccountSection } from './DeactivateAccountSection';
import { SecurityMethodsSection } from './SecurityMethodsSection';
import { TotpMfaSection } from './TotpMfaSection';
import { isChangePasswordFragment, useAccountFormDisclosure, useProfileErrorFocus } from './accountFocus';

export function AccountSecuritySettings() {
  const { setUserDirectly, logoutAll } = useAuth();
  const navigate = useNavigate();
  const { hash, key } = useLocation();
  const { open: passwordOpen, setOpen: setPasswordOpen, triggerRef: passwordTriggerRef, panelRef: passwordPanelRef } =
    useAccountFormDisclosure(isChangePasswordFragment(hash) ? key : undefined);
  const [currentPassword, setCurrentPassword] = useState('');
  const [newPassword, setNewPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [pwSaving, setPwSaving] = useState(false);
  const [pwMsg, setPwMsg] = useState<string | null>(null);
  const [pwError, setPwError] = useState<string | null>(null);
  const [pwFieldErrors, setPwFieldErrors] = useState<Record<string, string>>({});

  const [logoutAllOpen, setLogoutAllOpen] = useState(false);
  const [loggingOutAll, setLoggingOutAll] = useState(false);
  const [logoutAllError, setLogoutAllError] = useState<string | null>(null);
  const { formRef, focusFirstError } = useProfileErrorFocus();
  const { dialog: passwordDraftDialog, bypassNextNavigation } = useUnsavedChangesGuard(
    Boolean(currentPassword || newPassword || confirmPassword),
  );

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
    if (Object.keys(errs).length > 0) {
      focusFirstError();
      return;
    }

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
      focusFirstError();
      setPwError(getFriendlyErrorMessage(apiErr));
    } finally {
      setPwSaving(false);
    }
  };

  const handleLogoutAll = async () => {
    setLoggingOutAll(true);
    setLogoutAllError(null);
    bypassNextNavigation();
    try {
      const result = await logoutAll();
      // `superseded`: this browser holds another account; the transition overlay takes over.
      // `cancelled`: the offline check-in guard's Cancel; nothing was sent.
      if (result === 'signed_out') navigate('/login');
      else if (result === 'cancelled') setLoggingOutAll(false);
    } catch (err) {
      setLogoutAllError(getFriendlyErrorMessage(err));
      setLoggingOutAll(false);
    }
  };

  const changePassword = (
    <div>
      <h3 id="change-password" className="m-0">
        <Button
          ref={passwordTriggerRef}
          variant="outline"
          disabled={pwSaving}
          aria-expanded={passwordOpen}
          aria-controls="change-password-form"
          onClick={() => setPasswordOpen(!passwordOpen)}
        >
          Change password
        </Button>
      </h3>
      <div id="change-password-form" ref={passwordPanelRef} hidden={!passwordOpen} className="pt-4">
        <form ref={formRef} className="ui-flex ui-flex-col ui-gap-4" onSubmit={handleChangePassword} noValidate>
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
      </div>
    </div>
  );

  return (
    <section id="security" className="account-group" aria-label="Security settings">
      <SecurityMethodsSection changePassword={changePassword} />
      <TotpMfaSection />
      <div id="active-sessions" className="account-device-settings account-group">
        <div className="account-device-actions flex flex-wrap items-center justify-between gap-3">
          <p className="m-0 text-sm text-muted">Sign out on this device and every other device.</p>
          <Button variant="destructive-outline" onClick={() => setLogoutAllOpen(true)}>
            Sign out all devices
          </Button>
        </div>
        <MyAccountSecurityExtensions />
      </div>
      <DeactivateAccountSection />
      {passwordDraftDialog}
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
        {logoutAllError ? (
          <Alert tone="destructive" className="mt-4">
            {logoutAllError}
          </Alert>
        ) : null}
      </Modal>
    </section>
  );
}

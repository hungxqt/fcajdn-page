import { useEffect, useRef, useState, type FormEvent } from 'react';
import { useLocation } from 'react-router-dom';
import { QRCodeSVG } from 'qrcode.react';
import { Copy, Download, Printer, ShieldCheck, ShieldOff } from 'lucide-react';
import { useAuth } from '../../context/AuthContext';
import { ApiError, disableTotpMfa, enableTotpMfa, setupTotpMfa } from '../../lib/api';
import {
  extractFieldErrors,
  getFriendlyErrorMessage,
  parseStepUpRequiredError,
  type StepUpRequiredDetails,
} from '../../lib/errors';
import { StepUpModal } from './StepUpModal';
import { useAccountFormDisclosure } from './accountFocus';
import { formatEventDateTime } from '../../lib/format';
import { setCsrfToken } from '../../lib/csrf';
import { QR } from '../../lib/theme/palette.generated';
import type { TotpSetupResponse } from '../../types/api';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { Checkbox } from '../ui/Checkbox';
import { TextInput } from '../ui/FormFields';
import { Modal } from '../ui/Modal';

export function TotpMfaSection() {
  const { user, setUserDirectly } = useAuth();
  const { hash, key } = useLocation();
  const { open: setupOpen, setOpen: setSetupOpen, triggerRef: setupTriggerRef, panelRef: setupPanelRef } =
    useAccountFormDisclosure(hash === '#mfa-setup-password' ? key : undefined);

  const [setupPassword, setSetupPassword] = useState('');
  const [setupBusy, setSetupBusy] = useState(false);
  const [setupData, setSetupData] = useState<TotpSetupResponse | null>(null);
  const [secretCopied, setSecretCopied] = useState(false);

  const [verifyCode, setVerifyCode] = useState('');
  const [enableBusy, setEnableBusy] = useState(false);

  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [successMsg, setSuccessMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  const [recoveryCodes, setRecoveryCodes] = useState<string[] | null>(null);
  const [recoveryAck, setRecoveryAck] = useState(false);
  const [codesCopied, setCodesCopied] = useState(false);

  const [disableOpen, setDisableOpen] = useState(false);
  const [disablePassword, setDisablePassword] = useState('');
  const [disableMode, setDisableMode] = useState<'totp' | 'recovery'>('totp');
  const [disableFactor, setDisableFactor] = useState('');
  const [disableBusy, setDisableBusy] = useState(false);
  const [disableError, setDisableError] = useState<string | null>(null);
  const [disableFieldErrors, setDisableFieldErrors] = useState<Record<string, string>>({});
  const [stepUpState, setStepUpState] = useState<{
    details: StepUpRequiredDetails;
    pending:
      | { type: 'setup' }
      | { type: 'disable'; mode: 'totp' | 'recovery'; factor: string };
  } | null>(null);

  const verifyHeadingRef = useRef<HTMLHeadingElement | null>(null);
  const recoveryHeadingRef = useRef<HTMLHeadingElement | null>(null);
  const disableHeadingRef = useRef<HTMLHeadingElement | null>(null);

  useEffect(() => {
    if (setupData) {
      verifyHeadingRef.current?.focus();
    }
  }, [setupData]);

  useEffect(() => {
    if (recoveryCodes) {
      recoveryHeadingRef.current?.focus();
    }
  }, [recoveryCodes]);

  useEffect(() => {
    if (disableOpen) {
      disableHeadingRef.current?.focus();
    }
  }, [disableOpen]);

  if (!user) return null;

  const isMfaEnabled = Boolean(user.mfa_enabled);
  const remainingCodes = user.mfa_recovery_codes_remaining;

  const executeStartSetup = async (afterStepUp = false) => {
    setFieldErrors({});
    setSetupBusy(true);
    try {
      const res = await setupTotpMfa(
        !afterStepUp && setupPassword ? { current_password: setupPassword } : {},
      );
      setSetupData(res);
      setSetupPassword('');
      setVerifyCode('');
      setSecretCopied(false);
    } catch (err) {
      const stepUp = parseStepUpRequiredError(err);
      if (stepUp && !afterStepUp) {
        setStepUpState({ details: stepUp, pending: { type: 'setup' } });
        return;
      }
      const mapped = extractFieldErrors(err);
      if (err instanceof ApiError && err.code === 'invalid_credentials' && !mapped.current_password) {
        mapped.current_password = getFriendlyErrorMessage(err);
      }
      setFieldErrors(mapped);
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setSetupBusy(false);
    }
  };

  const handleStartSetup = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    setSuccessMsg(null);
    await executeStartSetup();
  };

  const handleConfirmEnable = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    setSuccessMsg(null);
    const cleaned = verifyCode.trim();
    if (!/^\d{6}$/.test(cleaned)) {
      setFieldErrors({ code: 'The verification code must be 6 digits.' });
      return;
    }
    setFieldErrors({});
    setEnableBusy(true);
    try {
      const res = await enableTotpMfa(cleaned);
      if (res.csrf_token) {
        setCsrfToken(res.csrf_token);
      }
      setUserDirectly(res.user);
      setSetupData(null);
      setVerifyCode('');
      setRecoveryCodes(res.recovery_codes);
      setRecoveryAck(false);
      setCodesCopied(false);
    } catch (err) {
      const mapped = extractFieldErrors(err);
      if (err instanceof ApiError && err.code === 'invalid_mfa_code') {
        setVerifyCode('');
      }
      if (err instanceof ApiError && (err.code === 'mfa_setup_expired' || err.code === 'mfa_setup_required')) {
        setSetupData(null);
      }
      setFieldErrors(mapped);
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setEnableBusy(false);
    }
  };

  const handleCopySecret = async () => {
    if (!setupData || !navigator.clipboard?.writeText) return;
    try {
      await navigator.clipboard.writeText(setupData.secret_base32);
      setSecretCopied(true);
    } catch {
      setSecretCopied(false);
    }
  };

  const handleCopyRecoveryCodes = async () => {
    if (!recoveryCodes || !navigator.clipboard?.writeText) return;
    try {
      await navigator.clipboard.writeText(recoveryCodes.join('\n'));
      setCodesCopied(true);
    } catch {
      setCodesCopied(false);
    }
  };

  const handleDownloadRecoveryCodes = () => {
    if (!recoveryCodes) return;
    const content = [
      'FCAJ Da Nang - Two-factor authentication recovery codes',
      `Account: ${user.email}`,
      'Each recovery code can only be used once. Store these somewhere safe.',
      '',
      ...recoveryCodes,
      '',
    ].join('\n');
    const blob = new Blob([content], { type: 'text/plain;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = 'fcaj-recovery-codes.txt';
    document.body.appendChild(link);
    link.click();
    link.remove();
    URL.revokeObjectURL(url);
  };

  const closeRecoveryModal = () => {
    if (!recoveryAck) return;
    setRecoveryCodes(null);
    setSuccessMsg('Two-factor authentication has been enabled. Save your recovery codes safely.');
  };

  const openDisableModal = () => {
    setDisablePassword('');
    setDisableMode('totp');
    setDisableFactor('');
    setDisableError(null);
    setDisableFieldErrors({});
    setDisableOpen(true);
  };

  const closeDisableModal = () => {
    if (disableBusy) return;
    setDisableOpen(false);
  };

  const executeDisable = async (
    mode: 'totp' | 'recovery',
    trimmedFactor: string,
    afterStepUp = false,
  ) => {
    setDisableBusy(true);
    try {
      const res = await disableTotpMfa({
        ...(!afterStepUp && disablePassword ? { current_password: disablePassword } : {}),
        code: mode === 'totp' ? trimmedFactor : null,
        recovery_code: mode === 'recovery' ? trimmedFactor : null,
      });
      if (res.csrf_token) {
        setCsrfToken(res.csrf_token);
      }
      setUserDirectly(res.user);
      setDisableOpen(false);
      setDisablePassword('');
      setDisableFactor('');
      setSuccessMsg('Two-factor authentication has been disabled.');
    } catch (err) {
      const stepUp = parseStepUpRequiredError(err);
      if (stepUp && !afterStepUp) {
        setDisableOpen(false);
        setStepUpState({
          details: stepUp,
          pending: { type: 'disable', mode, factor: trimmedFactor },
        });
        return;
      }
      const mapped = extractFieldErrors(err);
      if (err instanceof ApiError && err.code === 'invalid_mfa_code') {
        setDisableFactor('');
      }
      setDisableFieldErrors(mapped);
      setDisableError(getFriendlyErrorMessage(err));
    } finally {
      setDisableBusy(false);
    }
  };

  const handleConfirmDisable = async (e: FormEvent) => {
    e.preventDefault();
    setDisableError(null);
    const errs: Record<string, string> = {};
    const trimmedFactor = disableFactor.trim();
    if (disableMode === 'totp') {
      if (!/^\d{6}$/.test(trimmedFactor)) {
        errs.code = 'The verification code must be 6 digits.';
      }
    } else if (!trimmedFactor) {
      errs.recovery_code = 'Enter a recovery code.';
    }
    setDisableFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    await executeDisable(disableMode, trimmedFactor);
  };

  return (
    <>
      <Card id="mfa-security">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap items-center gap-2">
            <h3 className="section-title m-0">Two-factor authentication (2FA)</h3>
            <Badge tone={isMfaEnabled ? 'ink' : 'neutral'}>
              {isMfaEnabled ? (
                <>
                  <ShieldCheck size={13} aria-hidden="true" /> Enabled
                </>
              ) : (
                <>
                  <ShieldOff size={13} aria-hidden="true" /> Not enabled
                </>
              )}
            </Badge>
          </div>
          {isMfaEnabled ? (
            <Button type="button" variant="destructive-outline" onClick={openDisableModal}>
              Disable 2FA
            </Button>
          ) : null}
        </div>

        <p className="mt-2 mb-4 text-sm text-text-muted">
          Protect your account with an authenticator app (TOTP) and single-use recovery codes.
        </p>

        {errorMsg ? (
          <Alert tone="destructive" className="mb-4">
            {errorMsg}
          </Alert>
        ) : null}
        {successMsg ? (
          <Alert tone="success" className="mb-4">
            {successMsg}
          </Alert>
        ) : null}

        {isMfaEnabled ? (
          <div className="flex flex-col gap-3">
            <dl className="m-0 flex flex-col divide-y divide-border-hairline rounded-md border border-solid border-border-hairline bg-surface-subtle text-sm">
              <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-2.5">
                <dt className="font-medium text-text-muted">Authenticator app</dt>
                <dd className="m-0 font-medium text-text-strong">Active (RFC 6238 TOTP)</dd>
              </div>
              {user.mfa_enabled_at ? (
                <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-2.5">
                  <dt className="font-medium text-text-muted">Enabled at</dt>
                  <dd className="m-0 tabular-nums text-text-strong">
                    {formatEventDateTime(user.mfa_enabled_at)}
                  </dd>
                </div>
              ) : null}
              {typeof remainingCodes === 'number' ? (
                <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-2.5">
                  <dt className="font-medium text-text-muted">Remaining recovery codes</dt>
                  <dd className="m-0 tabular-nums text-text-strong">{remainingCodes} / 8</dd>
                </div>
              ) : null}
            </dl>
            {typeof remainingCodes === 'number' && remainingCodes <= 2 ? (
              <Alert tone="warning" title="Running low on recovery codes">
                You have {remainingCodes} unused recovery codes left. Disable and re-enable 2FA if
                you want to generate a new set.
              </Alert>
            ) : null}
          </div>
        ) : !setupData ? (
          <>
            {user.has_password ? (
              <Button
                ref={setupTriggerRef}
                variant="outline"
                disabled={setupBusy}
                aria-expanded={setupOpen}
                aria-controls="mfa-setup-form"
                onClick={() => setSetupOpen(!setupOpen)}
              >
                Set up 2FA
              </Button>
            ) : null}
            <div
              id="mfa-setup-form"
              ref={setupPanelRef}
              hidden={user.has_password && !setupOpen}
              className={user.has_password ? 'pt-4' : undefined}
            >
              <form className="form-stack" onSubmit={handleStartSetup} noValidate>
                  {user.has_password ? (
                    <TextInput
                      id="mfa-setup-password"
                      type="password"
                      autoComplete="current-password"
                      label="Current password"
                      required
                      placeholder="Enter current password to begin setup"
                      value={setupPassword}
                      onChange={(e) => {
                        setSetupPassword(e.target.value);
                        if (fieldErrors.current_password) {
                          setFieldErrors((prev) => ({ ...prev, current_password: '' }));
                        }
                      }}
                      error={fieldErrors.current_password}
                    />
                  ) : null}
                  <div>
                    <Button type="submit" loading={setupBusy}>
                      {user.has_password ? 'Start 2FA setup' : 'Set up 2FA'}
                    </Button>
                  </div>
              </form>
            </div>
          </>
        ) : (
          <div className="flex flex-col gap-4">
            <h4
              ref={verifyHeadingRef}
              tabIndex={-1}
              className="section-title m-0 rounded-sm outline-hidden focus-visible:shadow-focus"
            >
              Scan QR code and verify
            </h4>
            <div className="grid grid-cols-1 items-start gap-5 sm:grid-cols-[auto_minmax(0,1fr)]">
              <div className="theme-paper inline-flex rounded-md border border-solid border-border-hairline bg-surface-base p-3">
                <QRCodeSVG
                  value={setupData.otpauth_uri}
                  size={200}
                  level="M"
                  marginSize={4}
                  bgColor={QR.background}
                  fgColor={QR.foreground}
                  title="TOTP 2FA QR code"
                  className="block"
                />
              </div>
              <div className="flex flex-col gap-3">
                <p className="m-0 text-sm text-text-muted">
                  Scan this QR code with Google Authenticator, 1Password, or Bitwarden ({setupData.issuer} / {setupData.account_name}), or enter the setup key manually:
                </p>
                <div className="flex flex-wrap items-center gap-2 rounded-sm border border-solid border-border-hairline bg-surface-subtle px-3 py-2">
                  <code className="font-mono text-xs tracking-wider break-all text-text-strong">
                    {setupData.manual_entry_key}
                  </code>
                  <Button type="button" variant="secondary" size="sm" onClick={() => void handleCopySecret()}>
                    <Copy size={14} aria-hidden="true" />
                    {secretCopied ? 'Copied' : 'Copy key'}
                  </Button>
                </div>

                <form className="form-stack" onSubmit={handleConfirmEnable} noValidate>
                  <TextInput
                    id="enable-totp-code"
                    type="text"
                    inputMode="numeric"
                    autoComplete="one-time-code"
                    pattern="[0-9]{6}"
                    maxLength={6}
                    label="6-digit verification code"
                    required
                    placeholder="123456"
                    hint="Enter the 6-digit code shown in your authenticator app."
                    value={verifyCode}
                    onChange={(e) => {
                      setVerifyCode(e.target.value);
                      if (fieldErrors.code) {
                        setFieldErrors((prev) => ({ ...prev, code: '' }));
                      }
                    }}
                    error={fieldErrors.code}
                  />
                  <div className="flex flex-wrap gap-2">
                    <Button type="submit" loading={enableBusy}>
                      Verify &amp; enable 2FA
                    </Button>
                    <Button
                      type="button"
                      variant="secondary"
                      disabled={enableBusy}
                      onClick={() => {
                        setSetupData(null);
                        setVerifyCode('');
                        setFieldErrors({});
                      }}
                    >
                      Cancel
                    </Button>
                  </div>
                </form>
              </div>
            </div>
          </div>
        )}
      </Card>

      <Modal
        open={Boolean(recoveryCodes)}
        title="Save your single-use recovery codes"
        onClose={closeRecoveryModal}
        size="lg"
        footer={
          <Button type="button" disabled={!recoveryAck} onClick={closeRecoveryModal}>
            Done
          </Button>
        }
      >
        <div className="mfa-print-sheet flex flex-col gap-4">
          <h4
            ref={recoveryHeadingRef}
            tabIndex={-1}
            className="section-title m-0 rounded-sm outline-hidden focus-visible:shadow-focus"
          >
            Your 8 single-use recovery codes
          </h4>
          <Alert tone="warning">
            Store these codes in a password manager or safe place. You will not be able to view them
            again after closing this dialog.
          </Alert>
          <ul className="m-0 grid list-none grid-cols-1 gap-2 p-0 sm:grid-cols-2">
            {(recoveryCodes ?? []).map((code) => (
              <li
                key={code}
                className="rounded-sm border border-solid border-border-hairline bg-surface-subtle px-3 py-2 text-center font-mono text-sm font-semibold tracking-wider text-text-strong"
              >
                {code}
              </li>
            ))}
          </ul>
          <div className="flex flex-wrap gap-2">
            <Button type="button" variant="secondary" onClick={() => void handleCopyRecoveryCodes()}>
              <Copy size={14} aria-hidden="true" />
              {codesCopied ? 'Copied all' : 'Copy all'}
            </Button>
            <Button type="button" variant="secondary" onClick={handleDownloadRecoveryCodes}>
              <Download size={14} aria-hidden="true" />
              Download .txt
            </Button>
            <Button type="button" variant="secondary" onClick={() => window.print()}>
              <Printer size={14} aria-hidden="true" />
              Print codes
            </Button>
          </div>
          <label className="flex cursor-pointer items-start gap-2 text-sm text-text-default">
            <Checkbox
              checked={recoveryAck}
              onCheckedChange={(checked) => setRecoveryAck(checked === true)}
            />
            <span>I have saved these recovery codes somewhere safe.</span>
          </label>
        </div>
      </Modal>

      <Modal open={disableOpen} title="Disable two-factor authentication" onClose={closeDisableModal}>
        <form className="form-stack" onSubmit={handleConfirmDisable} noValidate>
          <h4
            ref={disableHeadingRef}
            tabIndex={-1}
            className="m-0 rounded-sm text-sm font-medium text-text-strong outline-hidden focus-visible:shadow-focus"
          >
            {user.has_password
              ? 'Confirm your password and second factor'
              : 'Confirm your second factor'}
          </h4>
          {disableError ? <Alert tone="destructive">{disableError}</Alert> : null}
          {user.has_password ? (
            <TextInput
              id="disable-totp-password"
              type="password"
              autoComplete="current-password"
              label="Current password"
              required
              value={disablePassword}
              onChange={(e) => {
                setDisablePassword(e.target.value);
                if (disableFieldErrors.current_password) {
                  setDisableFieldErrors((prev) => ({ ...prev, current_password: '' }));
                }
              }}
              error={disableFieldErrors.current_password}
            />
          ) : null}

          {disableMode === 'totp' ? (
            <TextInput
              id="disable-totp-code"
              type="text"
              inputMode="numeric"
              autoComplete="one-time-code"
              pattern="[0-9]{6}"
              maxLength={6}
              label="6-digit verification code"
              required
              placeholder="123456"
              hint="Enter the current 6-digit code from your authenticator app."
              value={disableFactor}
              onChange={(e) => {
                setDisableFactor(e.target.value);
                if (disableFieldErrors.code) {
                  setDisableFieldErrors((prev) => ({ ...prev, code: '' }));
                }
              }}
              error={disableFieldErrors.code}
            />
          ) : (
            <TextInput
              id="disable-recovery-code"
              type="text"
              autoComplete="off"
              spellCheck={false}
              label="Single-use recovery code"
              required
              placeholder="XXXXX-XXXXX"
              value={disableFactor}
              onChange={(e) => {
                setDisableFactor(e.target.value);
                if (disableFieldErrors.recovery_code) {
                  setDisableFieldErrors((prev) => ({ ...prev, recovery_code: '' }));
                }
              }}
              error={disableFieldErrors.recovery_code}
            />
          )}

          <div className="flex flex-wrap items-center justify-between gap-2">
            <Button
              type="button"
              variant="secondary"
              size="sm"
              disabled={disableBusy}
              onClick={() => {
                setDisableMode((prev) => (prev === 'totp' ? 'recovery' : 'totp'));
                setDisableFactor('');
                setDisableFieldErrors({});
                setDisableError(null);
              }}
            >
              {disableMode === 'totp' ? 'Use a recovery code instead' : 'Use 6-digit code instead'}
            </Button>
            <div className="flex gap-2">
              <Button type="button" variant="secondary" disabled={disableBusy} onClick={closeDisableModal}>
                Cancel
              </Button>
              <Button type="submit" variant="destructive" loading={disableBusy}>
                Disable 2FA
              </Button>
            </div>
          </div>
        </form>
      </Modal>

      {stepUpState ? (
        <StepUpModal
          open
          action={stepUpState.details.action}
          allowedMethods={stepUpState.details.allowedMethods}
          onClose={() => setStepUpState(null)}
          onVerified={async () => {
            const active = stepUpState;
            setStepUpState(null);
            if (active.pending.type === 'setup') {
              await executeStartSetup(true);
            } else {
              await executeDisable(active.pending.mode, active.pending.factor, true);
            }
          }}
        />
      ) : null}
    </>
  );
}

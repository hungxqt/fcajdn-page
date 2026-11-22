import { useEffect, useRef, useState, type FormEvent } from 'react';
import { QRCodeSVG } from 'qrcode.react';
import { Copy, Download, Printer, ShieldCheck, ShieldOff } from 'lucide-react';
import { useAuth } from '../../context/AuthContext';
import { useI18n } from '../../i18n/I18nContext';
import { ApiError, disableTotpMfa, enableTotpMfa, setupTotpMfa } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { saveSession } from '../../lib/storage';
import type { TotpSetupResponse } from '../../types/api';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { TextInput } from '../ui/FormFields';
import { Modal } from '../ui/Modal';

export function TotpMfaSection() {
  const { user, setUserDirectly } = useAuth();
  const { t } = useI18n();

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

  const handleStartSetup = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    setSuccessMsg(null);
    if (!setupPassword) {
      setFieldErrors({ current_password: t('me.mfa.setupPasswordRequired') });
      return;
    }
    setFieldErrors({});
    setSetupBusy(true);
    try {
      const res = await setupTotpMfa(setupPassword);
      setSetupData(res);
      setSetupPassword('');
      setVerifyCode('');
      setSecretCopied(false);
    } catch (err) {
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

  const handleConfirmEnable = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    setSuccessMsg(null);
    const cleaned = verifyCode.trim();
    if (!/^\d{6}$/.test(cleaned)) {
      setFieldErrors({ code: t('me.mfa.totpInvalidError') });
      return;
    }
    setFieldErrors({});
    setEnableBusy(true);
    try {
      const res = await enableTotpMfa(cleaned);
      saveSession(res.access_token, res.expires_in);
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
      t('me.mfa.recoveryFileHeader'),
      t('me.mfa.recoveryFileAccount', { email: user.email }),
      t('me.mfa.recoveryFileWarning'),
      '',
      ...recoveryCodes,
      '',
    ].join('\n');
    const blob = new Blob([content], { type: 'text/plain;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = 'eventhub-recovery-codes.txt';
    document.body.appendChild(link);
    link.click();
    link.remove();
    URL.revokeObjectURL(url);
  };

  const closeRecoveryModal = () => {
    if (!recoveryAck) return;
    setRecoveryCodes(null);
    setSuccessMsg(t('me.mfa.enableSuccessMsg'));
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

  const handleConfirmDisable = async (e: FormEvent) => {
    e.preventDefault();
    setDisableError(null);
    const errs: Record<string, string> = {};
    if (!disablePassword) {
      errs.current_password = t('me.mfa.disablePasswordRequired');
    }
    const trimmedFactor = disableFactor.trim();
    if (disableMode === 'totp') {
      if (!/^\d{6}$/.test(trimmedFactor)) {
        errs.code = t('me.mfa.totpInvalidError');
      }
    } else if (!trimmedFactor) {
      errs.recovery_code = t('me.mfa.disableRecoveryRequired');
    }
    setDisableFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    setDisableBusy(true);
    try {
      const res = await disableTotpMfa({
        current_password: disablePassword,
        code: disableMode === 'totp' ? trimmedFactor : null,
        recovery_code: disableMode === 'recovery' ? trimmedFactor : null,
      });
      saveSession(res.access_token, res.expires_in);
      setUserDirectly(res.user);
      setDisableOpen(false);
      setDisablePassword('');
      setDisableFactor('');
      setSuccessMsg(t('me.mfa.disableSuccessMsg'));
    } catch (err) {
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

  return (
    <>
      <Card id="mfa-security">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap items-center gap-2">
            <h2 className="section-title m-0">{t('me.mfa.title')}</h2>
            <Badge tone={isMfaEnabled ? 'ink' : 'neutral'}>
              {isMfaEnabled ? (
                <>
                  <ShieldCheck size={13} aria-hidden="true" /> {t('me.mfa.enabledBadge')}
                </>
              ) : (
                <>
                  <ShieldOff size={13} aria-hidden="true" /> {t('me.mfa.disabledBadge')}
                </>
              )}
            </Badge>
          </div>
          {isMfaEnabled ? (
            <Button type="button" variant="destructive-outline" onClick={openDisableModal}>
              {t('me.mfa.disableBtn')}
            </Button>
          ) : null}
        </div>

        <p className="text-sm text-muted mt-2 mb-4">
          {t('me.mfa.description')}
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
            <dl className="kv-list">
              <div className="kv-row">
                <dt>{t('me.mfa.statusTerm')}</dt>
                <dd>{t('me.mfa.statusValue')}</dd>
              </div>
              {user.mfa_enabled_at ? (
                <div className="kv-row">
                  <dt>{t('me.mfa.enabledAtTerm')}</dt>
                  <dd className="tabular-nums">{formatEventDateTime(user.mfa_enabled_at)}</dd>
                </div>
              ) : null}
              {typeof remainingCodes === 'number' ? (
                <div className="kv-row">
                  <dt>{t('me.mfa.remainingCodesTerm')}</dt>
                  <dd className="tabular-nums">
                    {t('me.mfa.remainingCodesValue', { count: remainingCodes })}
                  </dd>
                </div>
              ) : null}
            </dl>
            {typeof remainingCodes === 'number' && remainingCodes <= 2 ? (
              <Alert tone="warning" title={t('me.mfa.lowCodesTitle')}>
                {t('me.mfa.lowCodesBody', { count: remainingCodes })}
              </Alert>
            ) : null}
          </div>
        ) : !setupData ? (
          <form className="form-stack" onSubmit={handleStartSetup} noValidate>
            <TextInput
              id="mfa-setup-password"
              type="password"
              autoComplete="current-password"
              label={t('me.mfa.setupPasswordLabel')}
              required
              placeholder={t('me.mfa.setupPasswordPlaceholder')}
              value={setupPassword}
              onChange={(e) => {
                setSetupPassword(e.target.value);
                if (fieldErrors.current_password) {
                  setFieldErrors((prev) => ({ ...prev, current_password: '' }));
                }
              }}
              error={fieldErrors.current_password}
            />
            <div>
              <Button type="submit" loading={setupBusy}>
                {t('me.mfa.startSetupBtn')}
              </Button>
            </div>
          </form>
        ) : (
          <div className="flex flex-col gap-4">
            <h3
              ref={verifyHeadingRef}
              tabIndex={-1}
              className="section-title m-0 mfa-focus-heading"
            >
              {t('me.mfa.scanQrHeading')}
            </h3>
            <div className="mfa-setup-grid">
              <div className="mfa-qr-frame">
                <QRCodeSVG
                  value={setupData.otpauth_uri}
                  size={200}
                  level="M"
                  marginSize={4}
                  bgColor="#FFFFFF"
                  fgColor="#000000"
                  title={t('me.mfa.qrTitle')}
                  className="mfa-qr-svg"
                />
              </div>
              <div className="flex flex-col gap-3">
                <p className="text-sm text-muted m-0">
                  {t('me.mfa.scanInstructions', {
                    issuer: setupData.issuer,
                    account: setupData.account_name,
                  })}
                </p>
                <div className="mfa-secret-box">
                  <code className="mfa-secret-code">{setupData.manual_entry_key}</code>
                  <Button type="button" variant="secondary" size="sm" onClick={() => void handleCopySecret()}>
                    <Copy size={14} aria-hidden="true" />
                    {secretCopied ? t('common.copied') : t('me.mfa.copySecretBtn')}
                  </Button>
                </div>

                <form className="form-stack" onSubmit={handleConfirmEnable} noValidate>
                  <div className="field">
                    <label className="field-label" htmlFor="enable-totp-code">
                      {t('me.mfa.totpLabel')} <span aria-hidden="true">*</span>
                    </label>
                    <p id="enable-totp-code-hint" className="field-hint mt-0 mb-1">
                      {t('me.mfa.totpHint')}
                    </p>
                    <input
                      id="enable-totp-code"
                      type="text"
                      inputMode="numeric"
                      autoComplete="one-time-code"
                      pattern="[0-9]{6}"
                      maxLength={6}
                      required
                      placeholder="123456"
                      value={verifyCode}
                      onChange={(e) => {
                        setVerifyCode(e.target.value);
                        if (fieldErrors.code) {
                          setFieldErrors((prev) => ({ ...prev, code: '' }));
                        }
                      }}
                      aria-invalid={Boolean(fieldErrors.code) || undefined}
                      aria-describedby={
                        fieldErrors.code
                          ? 'enable-totp-code-hint enable-totp-code-error'
                          : 'enable-totp-code-hint'
                      }
                      className={`input ${fieldErrors.code ? 'input-error' : ''}`.trim()}
                    />
                    {fieldErrors.code ? (
                      <span id="enable-totp-code-error" className="field-error" role="alert">
                        {fieldErrors.code}
                      </span>
                    ) : null}
                  </div>
                  <div className="flex flex-wrap gap-2">
                    <Button type="submit" loading={enableBusy}>
                      {t('me.mfa.enableSubmitBtn')}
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
                      {t('me.mfa.cancelSetupBtn')}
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
        title={t('me.mfa.recoveryModalTitle')}
        onClose={closeRecoveryModal}
        size="lg"
        footer={
          <Button type="button" disabled={!recoveryAck} onClick={closeRecoveryModal}>
            {t('me.mfa.recoveryFinishBtn')}
          </Button>
        }
      >
        <div className="mfa-print-sheet flex flex-col gap-4">
          <h3
            ref={recoveryHeadingRef}
            tabIndex={-1}
            className="section-title m-0 mfa-focus-heading"
          >
            {t('me.mfa.recoveryHeading')}
          </h3>
          <Alert tone="warning">
            {t('me.mfa.recoveryWarning')}
          </Alert>
          <ul className="mfa-recovery-grid">
            {(recoveryCodes ?? []).map((code) => (
              <li key={code} className="mfa-recovery-item">
                {code}
              </li>
            ))}
          </ul>
          <div className="flex flex-wrap gap-2">
            <Button type="button" variant="secondary" onClick={() => void handleCopyRecoveryCodes()}>
              <Copy size={14} aria-hidden="true" />
              {codesCopied ? t('me.mfa.copiedAllBtn') : t('me.mfa.copyAllBtn')}
            </Button>
            <Button type="button" variant="secondary" onClick={handleDownloadRecoveryCodes}>
              <Download size={14} aria-hidden="true" />
              {t('me.mfa.downloadTxtBtn')}
            </Button>
            <Button type="button" variant="secondary" onClick={() => window.print()}>
              <Printer size={14} aria-hidden="true" />
              {t('me.mfa.printCodesBtn')}
            </Button>
          </div>
          <label className="mfa-ack-label">
            <input
              type="checkbox"
              checked={recoveryAck}
              onChange={(e) => setRecoveryAck(e.target.checked)}
            />
            <span>{t('me.mfa.recoveryAckLabel')}</span>
          </label>
        </div>
      </Modal>

      <Modal open={disableOpen} title={t('me.mfa.disableModalTitle')} onClose={closeDisableModal}>
        <form className="form-stack" onSubmit={handleConfirmDisable} noValidate>
          <h3
            ref={disableHeadingRef}
            tabIndex={-1}
            className="text-sm font-medium m-0 mfa-focus-heading"
          >
            {t('me.mfa.disableHeading')}
          </h3>
          {disableError ? <Alert tone="destructive">{disableError}</Alert> : null}
          <TextInput
            id="disable-totp-password"
            type="password"
            autoComplete="current-password"
            label={t('me.mfa.disablePasswordLabel')}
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

          {disableMode === 'totp' ? (
            <div className="field">
              <label className="field-label" htmlFor="disable-totp-code">
                {t('me.mfa.totpLabel')} <span aria-hidden="true">*</span>
              </label>
              <p id="disable-totp-code-hint" className="field-hint mt-0 mb-1">
                {t('me.mfa.disableTotpHint')}
              </p>
              <input
                id="disable-totp-code"
                type="text"
                inputMode="numeric"
                autoComplete="one-time-code"
                pattern="[0-9]{6}"
                maxLength={6}
                required
                placeholder="123456"
                value={disableFactor}
                onChange={(e) => {
                  setDisableFactor(e.target.value);
                  if (disableFieldErrors.code) {
                    setDisableFieldErrors((prev) => ({ ...prev, code: '' }));
                  }
                }}
                aria-invalid={Boolean(disableFieldErrors.code) || undefined}
                aria-describedby={
                  disableFieldErrors.code
                    ? 'disable-totp-code-hint disable-totp-code-error'
                    : 'disable-totp-code-hint'
                }
                className={`input ${disableFieldErrors.code ? 'input-error' : ''}`.trim()}
              />
              {disableFieldErrors.code ? (
                <span id="disable-totp-code-error" className="field-error" role="alert">
                  {disableFieldErrors.code}
                </span>
              ) : null}
            </div>
          ) : (
            <TextInput
              id="disable-recovery-code"
              type="text"
              autoComplete="off"
              spellCheck={false}
              label={t('me.mfa.disableRecoveryLabel')}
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
              {disableMode === 'totp'
                ? t('me.mfa.useRecoveryInstead')
                : t('me.mfa.useTotpInstead')}
            </Button>
            <div className="flex gap-2">
              <Button type="button" variant="secondary" disabled={disableBusy} onClick={closeDisableModal}>
                {t('common.cancel')}
              </Button>
              <Button type="submit" variant="destructive" loading={disableBusy}>
                {t('me.mfa.confirmDisableBtn')}
              </Button>
            </div>
          </div>
        </form>
      </Modal>
    </>
  );
}

import { useEffect, useRef, useState, type FormEvent } from 'react';
import { QRCodeSVG } from 'qrcode.react';
import { Copy, Download, Printer, ShieldCheck, ShieldOff } from 'lucide-react';
import { useAuth } from '../../context/AuthContext';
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
      setFieldErrors({ current_password: 'Vui lòng nhập mật khẩu hiện tại để tạo khóa 2FA.' });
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
      setFieldErrors({ code: 'Mã xác thực phải gồm đúng 6 chữ số.' });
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
      'EventHub — Mã khôi phục xác thực hai yếu tố (2FA)',
      `Tài khoản: ${user.email}`,
      'Mỗi mã chỉ sử dụng được một lần. Hãy lưu giữ ở nơi an toàn:',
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
    setSuccessMsg('Đã bật xác thực hai yếu tố (2FA) cho tài khoản của bạn.');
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
      errs.current_password = 'Vui lòng nhập mật khẩu hiện tại.';
    }
    const trimmedFactor = disableFactor.trim();
    if (disableMode === 'totp') {
      if (!/^\d{6}$/.test(trimmedFactor)) {
        errs.code = 'Mã xác thực phải gồm đúng 6 chữ số.';
      }
    } else if (!trimmedFactor) {
      errs.recovery_code = 'Vui lòng nhập một mã khôi phục.';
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
      setSuccessMsg('Đã tắt xác thực hai yếu tố (2FA). Các phiên đăng nhập cũ đã bị thu hồi.');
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
            <h2 className="section-title m-0">Xác thực hai yếu tố (2FA / TOTP)</h2>
            <Badge tone={isMfaEnabled ? 'ink' : 'neutral'}>
              {isMfaEnabled ? (
                <>
                  <ShieldCheck size={13} aria-hidden="true" /> Đã bật 2FA
                </>
              ) : (
                <>
                  <ShieldOff size={13} aria-hidden="true" /> Chưa bật 2FA
                </>
              )}
            </Badge>
          </div>
          {isMfaEnabled ? (
            <Button type="button" variant="destructive-outline" onClick={openDisableModal}>
              Tắt xác thực 2 yếu tố
            </Button>
          ) : null}
        </div>

        <p className="text-sm text-muted mt-2 mb-4">
          Bảo vệ tài khoản bằng mã xác thực 6 chữ số (TOTP) từ ứng dụng như Google Authenticator,
          1Password hoặc Bitwarden khi đăng nhập.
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
                <dt>Trạng thái</dt>
                <dd>Đang kích hoạt (TOTP SHA-1, 6 chữ số)</dd>
              </div>
              {user.mfa_enabled_at ? (
                <div className="kv-row">
                  <dt>Kích hoạt lúc</dt>
                  <dd className="tabular-nums">{formatEventDateTime(user.mfa_enabled_at)}</dd>
                </div>
              ) : null}
              {typeof remainingCodes === 'number' ? (
                <div className="kv-row">
                  <dt>Mã khôi phục còn lại</dt>
                  <dd className="tabular-nums">{remainingCodes} / 8 mã chưa sử dụng</dd>
                </div>
              ) : null}
            </dl>
            {typeof remainingCodes === 'number' && remainingCodes <= 2 ? (
              <Alert tone="warning" title="Sắp hết mã khôi phục">
                Bạn chỉ còn {remainingCodes} mã khôi phục. Nếu cần bộ mã mới, bạn có thể tắt 2FA và
                thiết lập lại ứng dụng xác thực.
              </Alert>
            ) : null}
          </div>
        ) : !setupData ? (
          <form className="form-stack" onSubmit={handleStartSetup} noValidate>
            <TextInput
              id="mfa-setup-password"
              type="password"
              autoComplete="current-password"
              label="Mật khẩu hiện tại để bắt đầu thiết lập"
              required
              placeholder="Nhập mật khẩu hiện tại"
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
                Tạo mã thiết lập 2FA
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
              Quét mã QR và nhập mã xác nhận 6 chữ số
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
                  title="Mã QR thiết lập ứng dụng xác thực"
                  className="mfa-qr-svg"
                />
              </div>
              <div className="flex flex-col gap-3">
                <p className="text-sm text-muted m-0">
                  Mở ứng dụng xác thực và quét mã QR, hoặc nhập thủ công khóa bí mật bên dưới (
                  {setupData.issuer} / {setupData.account_name}):
                </p>
                <div className="mfa-secret-box">
                  <code className="mfa-secret-code">{setupData.manual_entry_key}</code>
                  <Button type="button" variant="secondary" size="sm" onClick={() => void handleCopySecret()}>
                    <Copy size={14} aria-hidden="true" />
                    {secretCopied ? 'Đã sao chép' : 'Sao chép khóa'}
                  </Button>
                </div>

                <form className="form-stack" onSubmit={handleConfirmEnable} noValidate>
                  <div className="field">
                    <label className="field-label" htmlFor="enable-totp-code">
                      Mã xác thực 6 chữ số <span aria-hidden="true">*</span>
                    </label>
                    <p id="enable-totp-code-hint" className="field-hint mt-0 mb-1">
                      Nhập mã 6 chữ số đang hiển thị trên ứng dụng xác thực (hiệu lực 30 giây).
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
                      Xác nhận &amp; Bật 2FA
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
                      Hủy thiết lập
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
        title="Lưu mã khôi phục một lần"
        onClose={closeRecoveryModal}
        size="lg"
        footer={
          <Button type="button" disabled={!recoveryAck} onClick={closeRecoveryModal}>
            Hoàn tất
          </Button>
        }
      >
        <div className="mfa-print-sheet flex flex-col gap-4">
          <h3
            ref={recoveryHeadingRef}
            tabIndex={-1}
            className="section-title m-0 mfa-focus-heading"
          >
            8 mã khôi phục dự phòng (chỉ hiển thị một lần)
          </h3>
          <Alert tone="warning">
            Mỗi mã chỉ sử dụng được một lần khi bạn mất thiết bị xác thực. Hệ thống không thể hiển
            thị lại các mã này sau khi đóng hộp thoại.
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
              {codesCopied ? 'Đã sao chép tất cả' : 'Sao chép tất cả'}
            </Button>
            <Button type="button" variant="secondary" onClick={handleDownloadRecoveryCodes}>
              <Download size={14} aria-hidden="true" />
              Tải tệp .txt
            </Button>
            <Button type="button" variant="secondary" onClick={() => window.print()}>
              <Printer size={14} aria-hidden="true" />
              In mã
            </Button>
          </div>
          <label className="mfa-ack-label">
            <input
              type="checkbox"
              checked={recoveryAck}
              onChange={(e) => setRecoveryAck(e.target.checked)}
            />
            <span>Tôi đã lưu 8 mã khôi phục này ở nơi an toàn</span>
          </label>
        </div>
      </Modal>

      <Modal open={disableOpen} title="Tắt xác thực hai yếu tố (2FA)" onClose={closeDisableModal}>
        <form className="form-stack" onSubmit={handleConfirmDisable} noValidate>
          <h3
            ref={disableHeadingRef}
            tabIndex={-1}
            className="text-sm font-medium m-0 mfa-focus-heading"
          >
            Xác minh mật khẩu và yếu tố thứ hai để tắt 2FA
          </h3>
          {disableError ? <Alert tone="destructive">{disableError}</Alert> : null}
          <TextInput
            id="disable-totp-password"
            type="password"
            autoComplete="current-password"
            label="Mật khẩu hiện tại"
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
                Mã xác thực 6 chữ số <span aria-hidden="true">*</span>
              </label>
              <p id="disable-totp-code-hint" className="field-hint mt-0 mb-1">
                Nhập mã 6 chữ số từ ứng dụng xác thực.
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
              label="Mã khôi phục một lần"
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
              {disableMode === 'totp' ? 'Dùng mã khôi phục thay thế' : 'Dùng mã 6 chữ số'}
            </Button>
            <div className="flex gap-2">
              <Button type="button" variant="secondary" disabled={disableBusy} onClick={closeDisableModal}>
                Hủy
              </Button>
              <Button type="submit" variant="destructive" loading={disableBusy}>
                Xác nhận tắt 2FA
              </Button>
            </div>
          </div>
        </form>
      </Modal>
    </>
  );
}

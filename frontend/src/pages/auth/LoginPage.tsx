import { useEffect, useRef, useState, type FormEvent } from 'react';
import { KeyRound } from 'lucide-react';
import { Link, useLocation, useNavigate } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { TextInput } from '../../components/ui/FormFields';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { useAuth } from '../../context/AuthContext';
import { ApiError, apiFetch, beginPasskeyLogin, finishPasskeyLogin } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validateEmail } from '../../lib/validation';
import {
  getPasskeyCapabilities,
  parseRequestOptions,
  safeSignalUnknownCredential,
  serializeCredentialToJSON,
  type PasskeyCapabilities,
} from '../../lib/webauthn';

function sanitizeRedirectTarget(raw: unknown): string {
  if (typeof raw !== 'string') return '/events';
  if (!raw.startsWith('/') || raw.startsWith('//')) return '/events';
  return raw;
}

export function LoginPage() {
  useDocumentTitle('Sign in');
  const { login, completeMfaLogin, completePasskeyLogin, deactivatedReason, clearDeactivatedFlag } = useAuth();
  const navigate = useNavigate();
  const location = useLocation();
  const navState = location.state as { from?: string; accountDeactivated?: boolean } | null;
  const redirectTarget = sanitizeRedirectTarget(navState?.from);
  const showDeactivatedBanner = Boolean(navState?.accountDeactivated || deactivatedReason);

  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [needsVerification, setNeedsVerification] = useState(false);
  const [resending, setResending] = useState(false);
  const [resendDone, setResendDone] = useState(false);

  const [mfaChallenge, setMfaChallenge] = useState<{ token: string } | null>(null);
  const [factorMode, setFactorMode] = useState<'totp' | 'recovery'>('totp');
  const [mfaCode, setMfaCode] = useState('');
  const mfaHeadingRef = useRef<HTMLHeadingElement | null>(null);
  const [passkeyCap, setPasskeyCap] = useState<PasskeyCapabilities>({
    supported: false,
    conditionalGet: false,
    platformAuthenticator: false,
  });
  const [passkeyBusy, setPasskeyBusy] = useState(false);
  const conditionalAbortRef = useRef<AbortController | null>(null);

  useEffect(() => {
    if (mfaChallenge) {
      mfaHeadingRef.current?.focus();
    }
  }, [mfaChallenge]);

  useEffect(() => {
    if (mfaChallenge) return undefined;
    let active = true;
    const abortController = new AbortController();
    conditionalAbortRef.current = abortController;

    void (async () => {
      const capabilities = await getPasskeyCapabilities();
      if (!active || abortController.signal.aborted) return;
      setPasskeyCap(capabilities);
      if (!capabilities.conditionalGet) return;

      try {
        const optResp = await beginPasskeyLogin();
        const rawRpId = (optResp.options as { rpId?: unknown } | undefined)?.rpId;
        const rpId = typeof rawRpId === 'string' ? rawRpId : '';
        if (!active || abortController.signal.aborted) return;
        const publicKey = parseRequestOptions(optResp.options);
        const credential = (await navigator.credentials.get({
          publicKey,
          mediation: 'conditional',
          signal: abortController.signal,
        })) as PublicKeyCredential | null;
        if (!credential || !active || abortController.signal.aborted) return;

        setPasskeyBusy(true);
        try {
          const authResp = await finishPasskeyLogin({
            challenge_id: optResp.challenge_id,
            credential: serializeCredentialToJSON(credential),
          });
          if (!active) return;
          completePasskeyLogin(authResp);
          navigate(redirectTarget, { replace: true });
        } catch (err) {
          if (err instanceof ApiError && err.status === 404 && rpId && credential.id) {
            await safeSignalUnknownCredential(rpId, credential.id);
          }
          if (!active) return;
          if (err instanceof ApiError && err.code === 'account_suspended') {
            navigate('/account-suspended', { replace: true });
            return;
          }
          if (err instanceof ApiError && err.code === 'account_deactivated') {
            setErrorMsg('This account has been deactivated and cannot sign in again.');
            return;
          }
          setErrorMsg(getFriendlyErrorMessage(err));
        } finally {
          if (active) setPasskeyBusy(false);
        }
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        // Conditional mediation autofill failures stay silent until user triggers explicit passkey sign-in.
      }
    })();

    return () => {
      active = false;
      abortController.abort();
      if (conditionalAbortRef.current === abortController) {
        conditionalAbortRef.current = null;
      }
    };
  }, [completePasskeyLogin, mfaChallenge, navigate, redirectTarget]);

  const handlePasskeySignIn = async () => {
    conditionalAbortRef.current?.abort();
    conditionalAbortRef.current = null;
    setErrorMsg(null);
    setFieldErrors({});
    setNeedsVerification(false);
    setPasskeyBusy(true);

    let rpId = '';
    let chosenId = '';
    try {
      const optResp = await beginPasskeyLogin();
      const rawRpId = (optResp.options as { rpId?: unknown } | undefined)?.rpId;
      rpId = typeof rawRpId === 'string' ? rawRpId : '';
      const publicKey = parseRequestOptions(optResp.options);
      const credential = (await navigator.credentials.get({ publicKey })) as PublicKeyCredential | null;
      if (!credential) {
        setErrorMsg('No passkey was selected.');
        return;
      }
      chosenId = credential.id;
      const authResp = await finishPasskeyLogin({
        challenge_id: optResp.challenge_id,
        credential: serializeCredentialToJSON(credential),
      });
      completePasskeyLogin(authResp);
      navigate(redirectTarget, { replace: true });
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') return;
      if (err instanceof DOMException && err.name === 'NotAllowedError') {
        setErrorMsg('Passkey sign-in was canceled or timed out.');
        return;
      }
      if (err instanceof ApiError && err.status === 404 && rpId && chosenId) {
        await safeSignalUnknownCredential(rpId, chosenId);
      }
      if (err instanceof ApiError && err.code === 'account_suspended') {
        navigate('/account-suspended', { replace: true });
        return;
      }
      if (err instanceof ApiError && err.code === 'account_deactivated') {
        setErrorMsg('This account has been deactivated and cannot sign in again.');
        return;
      }
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setPasskeyBusy(false);
    }
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    setNeedsVerification(false);
    setResendDone(false);
    clearDeactivatedFlag?.();

    const localErrs: Record<string, string> = {};
    const emailErr = validateEmail(email);
    if (emailErr) localErrs.email = emailErr;
    if (!password) localErrs.password = 'Enter your password.';
    setFieldErrors(localErrs);
    if (Object.keys(localErrs).length > 0) return;

    setSubmitting(true);
    try {
      const outcome = await login(email, password);
      if (outcome.status === 'mfa_required') {
        setPassword('');
        setFactorMode('totp');
        setMfaCode('');
        setFieldErrors({});
        setErrorMsg(null);
        setMfaChallenge({ token: outcome.mfaChallengeToken });
        return;
      }
      navigate(redirectTarget, { replace: true });
    } catch (err) {
      if (err instanceof ApiError && err.code === 'account_suspended') {
        navigate('/account-suspended', { replace: true });
        return;
      }
      if (err instanceof ApiError && err.code === 'account_deactivated') {
        setFieldErrors({});
        setErrorMsg('This account has been deactivated and cannot sign in again.');
        return;
      }
      if (err instanceof ApiError && err.code === 'email_not_verified') {
        setNeedsVerification(true);
      }
      setFieldErrors(extractFieldErrors(err));
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleMfaSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!mfaChallenge) return;
    setErrorMsg(null);

    const trimmed = mfaCode.trim();
    const localErrs: Record<string, string> = {};
    if (factorMode === 'totp') {
      if (!/^\d{6}$/.test(trimmed)) {
        localErrs.code = 'The verification code must be 6 digits.';
      }
    } else if (!trimmed) {
      localErrs.recovery_code = 'Enter a recovery code.';
    }
    setFieldErrors(localErrs);
    if (Object.keys(localErrs).length > 0) return;

    setSubmitting(true);
    try {
      await completeMfaLogin({
        mfaChallengeToken: mfaChallenge.token,
        code: factorMode === 'totp' ? trimmed : undefined,
        recoveryCode: factorMode === 'recovery' ? trimmed : undefined,
      });
      navigate(redirectTarget, { replace: true });
    } catch (err) {
      if (err instanceof ApiError && err.code === 'account_suspended') {
        navigate('/account-suspended', { replace: true });
        return;
      }
      if (err instanceof ApiError && err.code === 'account_deactivated') {
        setMfaChallenge(null);
        setMfaCode('');
        setFieldErrors({});
        setErrorMsg('This account has been deactivated and cannot sign in again.');
        return;
      }
      if (err instanceof ApiError && err.code === 'invalid_mfa_code') {
        setMfaCode('');
        setFieldErrors(extractFieldErrors(err));
        setErrorMsg(getFriendlyErrorMessage(err));
        return;
      }
      if (
        err instanceof ApiError &&
        (err.code === 'invalid_token' || err.code === 'invalid_credentials')
      ) {
        setMfaChallenge(null);
        setMfaCode('');
      }
      setFieldErrors(extractFieldErrors(err));
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleResendVerification = async () => {
    const emailErr = validateEmail(email);
    if (emailErr) {
      setFieldErrors({ email: emailErr });
      return;
    }
    setResending(true);
    try {
      await apiFetch('/api/v1/auth/resend-verification', {
        method: 'POST',
        body: { email: email.trim() },
        skipAuthRedirect: true,
      });
      setResendDone(true);
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setResending(false);
    }
  };

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title text-2xl!">Sign in</h1>
        <p className="page-subtitle">Access your FCAJ Da Nang account.</p>

        {mfaChallenge ? (
          <form className="form-stack mt-6" onSubmit={handleMfaSubmit} noValidate>
            <h2
              ref={mfaHeadingRef}
              tabIndex={-1}
              className="section-title m-0 rounded-sm outline-hidden focus-visible:shadow-focus"
            >
              Two-factor authentication (2FA)
            </h2>
            <p className="m-0 text-sm text-text-muted">
              The account <strong>{email.trim()}</strong> requires a second factor to complete
              sign-in.
            </p>
            {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

            {factorMode === 'totp' ? (
              <TextInput
                id="login-mfa-code"
                type="text"
                inputMode="numeric"
                autoComplete="one-time-code"
                pattern="[0-9]{6}"
                maxLength={6}
                label="6-digit verification code"
                required
                placeholder="123456"
                hint="Enter the 6-digit code from your authenticator app."
                value={mfaCode}
                onChange={(e) => {
                  setMfaCode(e.target.value);
                  if (fieldErrors.code) {
                    setFieldErrors((prev) => ({ ...prev, code: '' }));
                  }
                }}
                error={fieldErrors.code}
              />
            ) : (
              <TextInput
                id="login-mfa-recovery-code"
                type="text"
                autoComplete="off"
                spellCheck={false}
                label="Single-use recovery code"
                required
                placeholder="XXXXX-XXXXX"
                value={mfaCode}
                onChange={(e) => {
                  setMfaCode(e.target.value);
                  if (fieldErrors.recovery_code) {
                    setFieldErrors((prev) => ({ ...prev, recovery_code: '' }));
                  }
                }}
                error={fieldErrors.recovery_code}
              />
            )}

            <Button type="submit" size="lg" loading={submitting} className="mt-2">
              Verify and sign in
            </Button>

            <div className="flex flex-wrap items-center justify-between gap-2">
              <Button
                type="button"
                variant="secondary"
                size="sm"
                disabled={submitting}
                onClick={() => {
                  setFactorMode((prev) => (prev === 'totp' ? 'recovery' : 'totp'));
                  setMfaCode('');
                  setFieldErrors({});
                  setErrorMsg(null);
                }}
              >
                {factorMode === 'totp' ? 'Use a recovery code instead' : 'Use 6-digit code'}
              </Button>
              <Button
                type="button"
                variant="secondary"
                size="sm"
                disabled={submitting}
                onClick={() => {
                  setMfaChallenge(null);
                  setMfaCode('');
                  setFieldErrors({});
                  setErrorMsg(null);
                }}
              >
                Back to sign in
              </Button>
            </div>
          </form>
        ) : (
          <form className="form-stack mt-6" onSubmit={handleSubmit} noValidate>
            {showDeactivatedBanner && !errorMsg ? (
              <Alert tone="info">
                {deactivatedReason ||
                  'Your account has been deactivated. Your sessions have been revoked.'}
              </Alert>
            ) : null}

            {errorMsg ? (
              <Alert
                tone="destructive"
                action={
                  needsVerification ? (
                    <Button
                      size="sm"
                      variant="outline"
                      loading={resending}
                      onClick={handleResendVerification}
                    >
                      Resend email
                    </Button>
                  ) : undefined
                }
              >
                {errorMsg}
              </Alert>
            ) : null}

            {resendDone ? (
              <Alert tone="success">
                If the email exists and is not verified, a new verification link has been sent to
                your inbox.
              </Alert>
            ) : null}

            <TextInput
              id="login-email"
              type="email"
              autoComplete="email webauthn"
              spellCheck={false}
              label="Email"
              required
              placeholder="you@example.com"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              error={fieldErrors.email}
            />

            <TextInput
              id="login-password"
              type="password"
              autoComplete="current-password"
              label="Password"
              required
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              error={fieldErrors.password}
            />

            <div className="flex items-center justify-between text-xs">
              <Link
                to="/forgot-password"
                className="ui-flex min-h-control-lg ui-items-center text-muted underline md:min-h-7"
              >
                Forgot password?
              </Link>
              <Link
                to="/register"
                className="ui-flex min-h-control-lg ui-items-center text-muted underline md:min-h-7"
              >
                Need an account? Register
              </Link>
            </div>

            <Button type="submit" size="lg" loading={submitting} disabled={passkeyBusy} className="mt-2">
              Sign in
            </Button>

            {passkeyCap.supported ? (
              <Button
                type="button"
                variant="secondary"
                size="lg"
                loading={passkeyBusy}
                disabled={submitting}
                onClick={() => void handlePasskeySignIn()}
              >
                <KeyRound className="size-ext-16" aria-hidden="true" />
                Sign in with passkey
              </Button>
            ) : null}
          </form>
        )}
      </Card>
    </div>
  );
}

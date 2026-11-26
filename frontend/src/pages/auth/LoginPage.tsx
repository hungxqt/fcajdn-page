import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { KeyRound } from 'lucide-react';
import { Link, useLocation, useNavigate, useSearchParams } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { TextInput } from '../../components/ui/FormFields';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { useAuth } from '../../context/AuthContext';
import { useRateLimitCooldown } from '../../hooks/useRateLimitCooldown';
import {
  ApiError,
  apiFetch,
  beginPasskeyLogin,
  cancelMfaLogin,
  finishPasskeyLogin,
  startGoogleOAuth,
} from '../../lib/api';
import { extractFieldErrors, getOAuthErrorMessage } from '../../lib/errors';
import { createClientAttemptId, guardImeEnterSubmit, presentAuthError } from '../../lib/formGuards';
import { redirectToOAuthAuthorizeUrl } from '../../lib/oauthRedirect';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validateEmail } from '../../lib/validation';
import {
  getPasskeyCapabilities,
  parseRequestOptions,
  safeSignalUnknownCredential,
  serializeCredentialToJSON,
  type PasskeyCapabilities,
} from '../../lib/webauthn';

const ALLOWED_REDIRECT_EXACT = new Set([
  '/',
  '/events',
  '/calendar',
  '/topics',
  '/speaker-apply',
  '/my/events',
  '/my/registrations',
  '/my/submissions',
  '/my/engagement',
  '/me',
  '/notifications',
  '/settings/notifications',
  '/privacy',
  '/terms',
]);

const ALLOWED_REDIRECT_PREFIXES = ['/events/', '/me/', '/admin', '/my/'];

function sanitizeRedirectTarget(raw: unknown): string {
  if (typeof raw !== 'string') return '/events';
  const trimmed = raw.trim();
  if (
    !trimmed.startsWith('/') ||
    trimmed.startsWith('//') ||
    trimmed.includes('\\') ||
    trimmed.includes('#')
  ) {
    return '/events';
  }
  const hasControlChar = Array.from(trimmed).some((ch) => {
    const code = ch.charCodeAt(0);
    return code < 0x20 || code === 0x7f;
  });
  if (hasControlChar || trimmed.length > 256) {
    return '/events';
  }
  const qIdx = trimmed.indexOf('?');
  const pathOnly = qIdx === -1 ? trimmed : trimmed.slice(0, qIdx);
  if (
    !(
      ALLOWED_REDIRECT_EXACT.has(pathOnly) ||
      ALLOWED_REDIRECT_PREFIXES.some((prefix) => pathOnly.startsWith(prefix))
    )
  ) {
    return '/events';
  }
  if (qIdx !== -1) {
    const queryLower = trimmed.slice(qIdx + 1).toLowerCase();
    for (const forbidden of [
      'token=',
      'code=',
      'state=',
      'mfa_challenge_token=',
      'oauth_error=',
    ]) {
      if (queryLower.includes(forbidden)) return '/events';
    }
  }
  return trimmed;
}

interface LoginErrorBanner {
  tone: 'warning' | 'destructive';
  message: string;
  isUncertainOutcome: boolean;
}

export function LoginPage() {
  useDocumentTitle('Sign in');
  const {
    authPhase,
    login,
    completeMfaLogin,
    completePasskeyLogin,
    reconcilePasskeyLogin,
    refreshUser,
    googleOAuthEnabled,
    mfaPending,
    deactivatedReason,
    clearDeactivatedFlag,
  } = useAuth();
  const navigate = useNavigate();
  const location = useLocation();
  const [searchParams, setSearchParams] = useSearchParams();
  const navState = location.state as { from?: string; accountDeactivated?: boolean } | null;
  const nextQueryTarget = searchParams.get('next');
  const redirectTarget = sanitizeRedirectTarget(navState?.from ?? nextQueryTarget);
  const showDeactivatedBanner = Boolean(navState?.accountDeactivated || deactivatedReason);

  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [checkingSession, setCheckingSession] = useState(false);
  const [errorBanner, setErrorBanner] = useState<LoginErrorBanner | null>(() => {
    const oauthError = searchParams.get('oauth_error');
    const message = getOAuthErrorMessage(oauthError);
    return message ? { tone: 'destructive', message, isUncertainOutcome: false } : null;
  });
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [needsVerification, setNeedsVerification] = useState(false);
  const [resending, setResending] = useState(false);
  const [resendDone, setResendDone] = useState(false);

  const [mfaChallenge, setMfaChallenge] = useState<{ token?: string; viaCookie?: boolean } | null>(() =>
    searchParams.get('mfa') === 'pending' ? { viaCookie: true } : null,
  );
  const [factorMode, setFactorMode] = useState<'totp' | 'recovery'>('totp');
  const [mfaCode, setMfaCode] = useState('');
  const mfaHeadingRef = useRef<HTMLHeadingElement | null>(null);
  const [passkeyCap, setPasskeyCap] = useState<PasskeyCapabilities>({
    supported: false,
    conditionalGet: false,
    platformAuthenticator: false,
  });
  const [passkeyBusy, setPasskeyBusy] = useState(false);
  const [googleBusy, setGoogleBusy] = useState(false);
  const [oauthAutoMfaDismissed, setOauthAutoMfaDismissed] = useState(false);
  const activeMfaChallenge = useMemo(
    () => mfaChallenge ?? (mfaPending && !oauthAutoMfaDismissed ? { viaCookie: true } : null),
    [mfaChallenge, mfaPending, oauthAutoMfaDismissed],
  );
  const conditionalAbortRef = useRef<AbortController | null>(null);
  const conditionalStartedRef = useRef(false);

  // Synchronous guards block double-clicks and rapid Enter presses before React state flushes.
  const submitGuardRef = useRef(false);
  const mfaGuardRef = useRef(false);
  const passkeyGuardRef = useRef(false);
  const resendGuardRef = useRef(false);
  const sessionCheckGuardRef = useRef(false);
  const mountedRef = useRef(true);

  const cooldown = useRateLimitCooldown();

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      submitGuardRef.current = false;
      mfaGuardRef.current = false;
      passkeyGuardRef.current = false;
      resendGuardRef.current = false;
      sessionCheckGuardRef.current = false;
      conditionalAbortRef.current?.abort();
      conditionalAbortRef.current = null;
    };
  }, []);

  useEffect(() => {
    const oauthError = searchParams.get('oauth_error');
    const mfaQuery = searchParams.get('mfa');
    if (oauthError === 'account_suspended') {
      navigate('/account-suspended', { replace: true });
      return;
    }
    if (!oauthError && mfaQuery !== 'pending') return;
    const nextParams = new URLSearchParams(searchParams);
    nextParams.delete('oauth_error');
    nextParams.delete('mfa');
    setSearchParams(nextParams, { replace: true });
  }, [navigate, searchParams, setSearchParams]);

  useEffect(() => {
    if (activeMfaChallenge) {
      conditionalAbortRef.current?.abort();
      conditionalAbortRef.current = null;
      conditionalStartedRef.current = false;
      mfaHeadingRef.current?.focus();
    }
  }, [activeMfaChallenge]);

  // Capability check runs locally without hitting backend APIs so initial guest load triggers only /bootstrap.
  useEffect(() => {
    if (activeMfaChallenge) return undefined;
    let active = true;
    void (async () => {
      const capabilities = await getPasskeyCapabilities();
      if (active && mountedRef.current) {
        setPasskeyCap(capabilities);
      }
    })();
    return () => {
      active = false;
    };
  }, [activeMfaChallenge]);

  const startConditionalPasskey = useCallback(() => {
    if (
      activeMfaChallenge ||
      !passkeyCap.conditionalGet ||
      conditionalStartedRef.current ||
      passkeyGuardRef.current ||
      submitGuardRef.current
    ) {
      return;
    }
    conditionalStartedRef.current = true;
    const abortController = new AbortController();
    conditionalAbortRef.current = abortController;

    void (async () => {
      try {
        const optResp = await beginPasskeyLogin();
        const rawRpId = (optResp.options as { rpId?: unknown } | undefined)?.rpId;
        const rpId = typeof rawRpId === 'string' ? rawRpId : '';
        if (!mountedRef.current || abortController.signal.aborted) return;
        const publicKey = parseRequestOptions(optResp.options);
        const credential = (await navigator.credentials.get({
          publicKey,
          mediation: 'conditional',
          signal: abortController.signal,
        })) as PublicKeyCredential | null;
        if (!credential || !mountedRef.current || abortController.signal.aborted) return;
        if (passkeyGuardRef.current) return;

        passkeyGuardRef.current = true;
        setPasskeyBusy(true);
        const attemptId = createClientAttemptId();
        try {
          const authResp = await finishPasskeyLogin(
            {
              challenge_id: optResp.challenge_id,
              credential: serializeCredentialToJSON(credential),
            },
            { attemptId },
          );
          if (!mountedRef.current) return;
          completePasskeyLogin(authResp);
          navigate(redirectTarget, { replace: true });
        } catch (err) {
          if (err instanceof ApiError && err.status === 404 && rpId && credential.id) {
            await safeSignalUnknownCredential(rpId, credential.id);
          }
          try {
            const recoveredUser = await reconcilePasskeyLogin(attemptId, err);
            if (!mountedRef.current) return;
            void recoveredUser;
            navigate(redirectTarget, { replace: true });
            return;
          } catch (finalErr) {
            if (!mountedRef.current) return;
            if (finalErr instanceof ApiError && finalErr.code === 'account_suspended') {
              navigate('/account-suspended', { replace: true });
              return;
            }
            if (finalErr instanceof ApiError && finalErr.code === 'account_deactivated') {
              setErrorBanner({
                tone: 'destructive',
                message: 'This account has been deactivated and cannot sign in again.',
                isUncertainOutcome: false,
              });
              return;
            }
            const presented = presentAuthError(finalErr);
            if (presented.retryAfterSeconds !== null) {
              cooldown.startCooldown(presented.retryAfterSeconds);
            }
            setErrorBanner({
              tone: presented.tone,
              message: presented.message,
              isUncertainOutcome: presented.isUncertainOutcome,
            });
          }
        } finally {
          passkeyGuardRef.current = false;
          if (mountedRef.current) setPasskeyBusy(false);
        }
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        // Conditional mediation autofill failures stay silent until user triggers explicit passkey sign-in.
      }
    })();
  }, [
    activeMfaChallenge,
    completePasskeyLogin,
    cooldown,
    navigate,
    passkeyCap.conditionalGet,
    reconcilePasskeyLogin,
    redirectTarget,
  ]);

  const applyPresentedError = useCallback(
    (err: unknown) => {
      const presented = presentAuthError(err);
      if (presented.retryAfterSeconds !== null) {
        cooldown.startCooldown(presented.retryAfterSeconds);
      }
      setErrorBanner({
        tone: presented.tone,
        message: presented.message,
        isUncertainOutcome: presented.isUncertainOutcome,
      });
    },
    [cooldown],
  );

  const handleCheckSessionStatus = async () => {
    if (sessionCheckGuardRef.current) return;
    sessionCheckGuardRef.current = true;
    setCheckingSession(true);
    try {
      const resolvedUser = await refreshUser({ forceRefresh: true });
      if (!mountedRef.current) return;
      if (resolvedUser) {
        navigate(redirectTarget, { replace: true });
        return;
      }
      setErrorBanner({
        tone: 'warning',
        message:
          'No active session was found yet. Your connection may still be unstable—submit again when ready.',
        isUncertainOutcome: false,
      });
    } catch (err) {
      if (mountedRef.current) {
        applyPresentedError(err);
      }
    } finally {
      sessionCheckGuardRef.current = false;
      if (mountedRef.current) {
        setCheckingSession(false);
      }
    }
  };

  const handlePasskeySignIn = async () => {
    if (passkeyGuardRef.current || submitGuardRef.current || cooldown.isCoolingDown) {
      return;
    }
    passkeyGuardRef.current = true;
    conditionalAbortRef.current?.abort();
    conditionalAbortRef.current = null;
    conditionalStartedRef.current = false;

    setErrorBanner(null);
    setFieldErrors({});
    setNeedsVerification(false);
    setPasskeyBusy(true);

    let rpId = '';
    let chosenId = '';
    const attemptId = createClientAttemptId();
    try {
      const optResp = await beginPasskeyLogin();
      const rawRpId = (optResp.options as { rpId?: unknown } | undefined)?.rpId;
      rpId = typeof rawRpId === 'string' ? rawRpId : '';
      const publicKey = parseRequestOptions(optResp.options);
      const credential = (await navigator.credentials.get({ publicKey })) as PublicKeyCredential | null;
      if (!credential) {
        if (mountedRef.current) {
          setErrorBanner({
            tone: 'warning',
            message: 'No passkey was selected.',
            isUncertainOutcome: false,
          });
        }
        return;
      }
      chosenId = credential.id;
      const authResp = await finishPasskeyLogin(
        {
          challenge_id: optResp.challenge_id,
          credential: serializeCredentialToJSON(credential),
        },
        { attemptId },
      );
      if (!mountedRef.current) return;
      completePasskeyLogin(authResp);
      navigate(redirectTarget, { replace: true });
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') return;
      if (err instanceof DOMException && err.name === 'NotAllowedError') {
        if (mountedRef.current) {
          setErrorBanner({
            tone: 'warning',
            message: 'Passkey sign-in was canceled or timed out.',
            isUncertainOutcome: false,
          });
        }
        return;
      }
      if (err instanceof ApiError && err.status === 404 && rpId && chosenId) {
        await safeSignalUnknownCredential(rpId, chosenId);
      }
      try {
        await reconcilePasskeyLogin(attemptId, err);
        if (!mountedRef.current) return;
        navigate(redirectTarget, { replace: true });
      } catch (finalErr) {
        if (!mountedRef.current) return;
        if (finalErr instanceof ApiError && finalErr.code === 'account_suspended') {
          navigate('/account-suspended', { replace: true });
          return;
        }
        if (finalErr instanceof ApiError && finalErr.code === 'account_deactivated') {
          setErrorBanner({
            tone: 'destructive',
            message: 'This account has been deactivated and cannot sign in again.',
            isUncertainOutcome: false,
          });
          return;
        }
        applyPresentedError(finalErr);
      }
    } finally {
      passkeyGuardRef.current = false;
      if (mountedRef.current) {
        setPasskeyBusy(false);
      }
    }
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (submitGuardRef.current || passkeyGuardRef.current || cooldown.isCoolingDown) {
      return;
    }

    setErrorBanner(null);
    setNeedsVerification(false);
    setResendDone(false);
    clearDeactivatedFlag?.();

    const localErrs: Record<string, string> = {};
    const emailErr = validateEmail(email);
    if (emailErr) localErrs.email = emailErr;
    if (!password) localErrs.password = 'Enter your password.';
    setFieldErrors(localErrs);
    if (Object.keys(localErrs).length > 0) return;

    conditionalAbortRef.current?.abort();
    conditionalAbortRef.current = null;
    submitGuardRef.current = true;
    setSubmitting(true);
    try {
      const outcome = await login(email, password);
      if (!mountedRef.current) return;
      if (outcome.status === 'mfa_required') {
        setPassword('');
        setFactorMode('totp');
        setMfaCode('');
        setFieldErrors({});
        setErrorBanner(null);
        cooldown.clearCooldown();
        setMfaChallenge({ token: outcome.mfaChallengeToken });
        return;
      }
      navigate(redirectTarget, { replace: true });
    } catch (err) {
      if (!mountedRef.current) return;
      if (err instanceof ApiError && err.code === 'account_suspended') {
        navigate('/account-suspended', { replace: true });
        return;
      }
      if (err instanceof ApiError && err.code === 'account_deactivated') {
        setFieldErrors({});
        setErrorBanner({
          tone: 'destructive',
          message: 'This account has been deactivated and cannot sign in again.',
          isUncertainOutcome: false,
        });
        return;
      }
      if (err instanceof ApiError && err.code === 'email_not_verified') {
        setNeedsVerification(true);
      }
      setFieldErrors(extractFieldErrors(err));
      applyPresentedError(err);
    } finally {
      submitGuardRef.current = false;
      if (mountedRef.current) {
        setSubmitting(false);
      }
    }
  };

  const handleMfaSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!activeMfaChallenge || mfaGuardRef.current || cooldown.isCoolingDown) {
      return;
    }
    setErrorBanner(null);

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

    mfaGuardRef.current = true;
    setSubmitting(true);
    try {
      await completeMfaLogin({
        mfaChallengeToken: activeMfaChallenge.token,
        code: factorMode === 'totp' ? trimmed : undefined,
        recoveryCode: factorMode === 'recovery' ? trimmed : undefined,
      });
      if (!mountedRef.current) return;
      navigate(redirectTarget, { replace: true });
    } catch (err) {
      if (!mountedRef.current) return;
      if (err instanceof ApiError && err.code === 'account_suspended') {
        navigate('/account-suspended', { replace: true });
        return;
      }
      if (err instanceof ApiError && err.code === 'account_deactivated') {
        setMfaChallenge(null);
        setMfaCode('');
        setFieldErrors({});
        setErrorBanner({
          tone: 'destructive',
          message: 'This account has been deactivated and cannot sign in again.',
          isUncertainOutcome: false,
        });
        return;
      }
      if (err instanceof ApiError && err.code === 'invalid_mfa_code') {
        setMfaCode('');
        setFieldErrors(extractFieldErrors(err));
        applyPresentedError(err);
        return;
      }
      if (
        err instanceof ApiError &&
        (err.code === 'invalid_token' ||
          err.code === 'invalid_credentials' ||
          err.code === 'unauthorized')
      ) {
        setOauthAutoMfaDismissed(true);
        setMfaChallenge(null);
        setMfaCode('');
      }
      setFieldErrors(extractFieldErrors(err));
      applyPresentedError(err);
    } finally {
      mfaGuardRef.current = false;
      if (mountedRef.current) {
        setSubmitting(false);
      }
    }
  };

  const handleGoogleSignIn = async () => {
    if (submitting || passkeyBusy || googleBusy || cooldown.isCoolingDown) {
      return;
    }
    conditionalAbortRef.current?.abort();
    conditionalAbortRef.current = null;
    setErrorBanner(null);
    setNeedsVerification(false);
    setResendDone(false);
    clearDeactivatedFlag?.();
    setGoogleBusy(true);
    try {
      const start = await startGoogleOAuth({
        intent: 'login',
        redirect_after: redirectTarget,
      });
      if (!mountedRef.current) return;
      redirectToOAuthAuthorizeUrl(start.authorize_url);
    } catch (err) {
      if (!mountedRef.current) return;
      setGoogleBusy(false);
      applyPresentedError(err);
    }
  };

  const handleResendVerification = async () => {
    if (resendGuardRef.current || cooldown.isCoolingDown) return;
    const emailErr = validateEmail(email);
    if (emailErr) {
      setFieldErrors({ email: emailErr });
      return;
    }
    resendGuardRef.current = true;
    setResending(true);
    try {
      await apiFetch('/api/v1/auth/resend-verification', {
        method: 'POST',
        body: { email: email.trim() },
        skipAuthRedirect: true,
      });
      if (mountedRef.current) {
        setResendDone(true);
      }
    } catch (err) {
      if (mountedRef.current) {
        applyPresentedError(err);
      }
    } finally {
      resendGuardRef.current = false;
      if (mountedRef.current) {
        setResending(false);
      }
    }
  };

  const bannerMessage =
    errorBanner && cooldown.isCoolingDown
      ? `${errorBanner.message} You can retry in ${cooldown.remainingSeconds}s.`
      : errorBanner?.message;

  const isFormBusy = submitting || passkeyBusy || googleBusy;
  const submitDisabled = passkeyBusy || googleBusy || cooldown.isCoolingDown;

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title text-2xl!">Sign in</h1>
        <p className="page-subtitle">Access your FCAJ Da Nang account.</p>

        {activeMfaChallenge ? (
          <form
            className="form-stack mt-6"
            onSubmit={handleMfaSubmit}
            onKeyDown={guardImeEnterSubmit}
            noValidate
          >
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
            {authPhase === 'recovering_session' ? (
              <Alert tone="info">Confirming whether your verification succeeded...</Alert>
            ) : null}
            {bannerMessage ? (
              <Alert
                tone={errorBanner?.tone ?? 'destructive'}
                action={
                  errorBanner?.isUncertainOutcome ? (
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      loading={checkingSession}
                      onClick={() => void handleCheckSessionStatus()}
                    >
                      Check sign-in status
                    </Button>
                  ) : undefined
                }
              >
                {bannerMessage}
              </Alert>
            ) : null}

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

            <Button
              type="submit"
              size="lg"
              loading={submitting}
              disabled={cooldown.isCoolingDown}
              className="mt-2"
            >
              {cooldown.isCoolingDown
                ? `Wait ${cooldown.remainingSeconds}s`
                : 'Verify and sign in'}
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
                  setErrorBanner(null);
                  cooldown.clearCooldown();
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
                  setOauthAutoMfaDismissed(true);
                  setMfaChallenge(null);
                  setMfaCode('');
                  setFieldErrors({});
                  setErrorBanner(null);
                  cooldown.clearCooldown();
                  void cancelMfaLogin().catch(() => {});
                }}
              >
                Back to sign in
              </Button>
            </div>
          </form>
        ) : (
          <form
            className="form-stack mt-6"
            onSubmit={handleSubmit}
            onKeyDown={guardImeEnterSubmit}
            noValidate
          >
            {showDeactivatedBanner && !bannerMessage ? (
              <Alert tone="info">
                {deactivatedReason ||
                  'Your account has been deactivated. Your sessions have been revoked.'}
              </Alert>
            ) : null}

            {authPhase === 'recovering_session' ? (
              <Alert tone="info">Confirming whether your previous sign-in succeeded...</Alert>
            ) : null}

            {bannerMessage ? (
              <Alert
                tone={errorBanner?.tone ?? 'destructive'}
                action={
                  errorBanner?.isUncertainOutcome ? (
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      loading={checkingSession}
                      onClick={() => void handleCheckSessionStatus()}
                    >
                      Check sign-in status
                    </Button>
                  ) : needsVerification ? (
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      loading={resending}
                      disabled={cooldown.isCoolingDown}
                      onClick={() => void handleResendVerification()}
                    >
                      Resend email
                    </Button>
                  ) : undefined
                }
              >
                {bannerMessage}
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
              autoComplete="username webauthn"
              spellCheck={false}
              label="Email"
              required
              placeholder="you@example.com"
              value={email}
              onFocus={startConditionalPasskey}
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

            <Button
              type="submit"
              size="lg"
              loading={submitting}
              disabled={submitDisabled}
              className="mt-2"
            >
              {cooldown.isCoolingDown ? `Wait ${cooldown.remainingSeconds}s` : 'Sign in'}
            </Button>

            {passkeyCap.supported ? (
              <Button
                type="button"
                variant="secondary"
                size="lg"
                loading={passkeyBusy}
                disabled={isFormBusy || googleBusy || cooldown.isCoolingDown}
                onClick={() => void handlePasskeySignIn()}
              >
                <KeyRound className="size-ext-16" aria-hidden="true" />
                Sign in with passkey
              </Button>
            ) : null}

            {googleOAuthEnabled ? (
              <Button
                type="button"
                variant="outline"
                size="lg"
                loading={googleBusy}
                disabled={isFormBusy || googleBusy || cooldown.isCoolingDown}
                onClick={() => void handleGoogleSignIn()}
              >
                Continue with Google
              </Button>
            ) : null}

            <p className="mt-1 text-center text-xs text-muted">
              By continuing, you agree to our{' '}
              <Link to="/terms" className="underline">
                Terms of Service
              </Link>{' '}
              and{' '}
              <Link to="/privacy" className="underline">
                Privacy Policy
              </Link>
              .
            </p>
          </form>
        )}
      </Card>
    </div>
  );
}

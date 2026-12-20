import { useCallback, useEffect, useId, useMemo, useRef, useState, type FormEvent } from 'react';
import { KeyRound } from 'lucide-react';
import { Link, useLocation, useNavigate, useSearchParams } from 'react-router-dom';
import { TextInput } from '../ui/FormFields';
import { Button } from '../ui/Button';
import { Alert } from '../ui/Alert';
import { useAuth, type AddAccountSignIn } from '../../context/AuthContext';
import { useRateLimitCooldown } from '../../hooks/useRateLimitCooldown';
import {
  ApiError,
  apiFetch,
  beginPasskeyLogin,
  cancelMfaLogin,
  finishPasskeyLogin,
  startGoogleOAuth,
} from '../../lib/api';
import { extractFieldErrors, getOAuthErrorMessage, type StepUpAllowedMethod } from '../../lib/errors';
import { createClientAttemptId, guardImeEnterSubmit, presentAuthError } from '../../lib/formGuards';
import { rememberGoogleReauthTarget } from '../../lib/googleReauthTarget';
import { redirectToOAuthAuthorizeUrl } from '../../lib/oauthRedirect';
import { DEFAULT_AFTER_LOGIN_PATH, readNextParam, safeReturnPath, withNextParam } from '../../lib/redirect';
import { beforeAccountOperation } from '../../lib/requestIdentity';
import { landingAfterSwitch } from '../../lib/routeAccess';
import { validateEmail } from '../../lib/validation';
import {
  getPasskeyCapabilities,
  parseRequestOptions,
  safeSignalUnknownCredential,
  serializeCredentialToJSON,
  type PasskeyCapabilities,
} from '../../lib/webauthn';
import type { AccountMemberView } from '../../types/api';

interface LoginErrorBanner {
  tone: 'warning' | 'destructive';
  message: string;
  isUncertainOutcome: boolean;
}

/**
 * `login`: the sign-in page. `add`: Add another account (the browser keeps its other accounts).
 * `reauth`: "Verify it's you" / "Sign in again" for one member of this browser's list.
 */
export type LoginFormMode = 'login' | 'add' | 'reauth';

export interface LoginFormProps {
  mode: LoginFormMode;
  /** `reauth`: the member being re-authenticated; its email is fixed. */
  account?: AccountMemberView | null;
  /** `reauth`: sign-in methods the account has; `null` offers every method this site has. */
  allowedMethods?: StepUpAllowedMethod[] | null;
  /** `add` and `reauth`: the page the flow started from (the landing is derived from it). */
  fromPath?: string | null;
  /** `reauth`: opened from the transition overlay ("Switch back to <A>"). */
  fromOverlay?: boolean;
  /** `add`: open on the second-factor step (the Google MFA-pending landing). */
  startWithMfa?: boolean;
  /** `add` on the Google MFA-pending landing: the member that Google sign-in re-authenticates. */
  reauthAccountId?: string | null;
  /** `add`: a message the page shows first (an `oauth_error` it did not handle itself). */
  initialError?: string | null;
  /** `add` and `reauth`: takes care of an add-mode refusal; returns true when it did. */
  onAddModeError?: (err: ApiError) => boolean;
}

const ADD_ACCOUNT_DISABLED_MESSAGE =
  'Adding accounts is turned off on this site, so this sign-in was not sent.';
const ADD_ACCOUNT_UNREACHABLE_MESSAGE =
  'Could not reach the server to check this browser’s accounts. Check your connection and try again.';

/**
 * The sign-in form: password with the second-factor step, passkey and Google. The sign-in page
 * renders it in `login` mode; Add another account and the "Verify it's you" dialog render it in
 * add mode, where every request carries `intent: 'add_account'` (and `reauth_account_id` for a
 * re-authentication) and success reloads the tab as the new account (ADR-multi-account 3.9.4).
 */
export function LoginForm({
  mode,
  account = null,
  allowedMethods = null,
  fromPath = null,
  fromOverlay = false,
  startWithMfa = false,
  reauthAccountId = null,
  initialError = null,
  onAddModeError,
}: LoginFormProps) {
  const isLogin = mode === 'login';
  const reauthAccount = mode === 'reauth' ? account : null;
  const {
    authPhase,
    login,
    completeMfaLogin,
    completePasskeyLogin,
    reconcilePasskeyLogin,
    finishPasskeyAccountEntry,
    checkAddAccountAvailable,
    refreshUser,
    googleOAuthEnabled,
    mfaPending,
    deactivatedReason,
    clearDeactivatedFlag,
  } = useAuth();
  const navigate = useNavigate();
  const location = useLocation();
  const [searchParams, setSearchParams] = useSearchParams();
  const fieldPrefix = useId();
  const navState = location.state as { from?: string; accountDeactivated?: boolean } | null;
  // Guards pass `state.from`; public links, the bottom bar and the Google MFA callback
  // (`/login?mfa=pending&next=…`) pass `?next=`. One sanitizer: `lib/redirect.ts`.
  const returnPath = safeReturnPath(navState?.from) ?? readNextParam(searchParams);
  const redirectTarget = returnPath ?? DEFAULT_AFTER_LOGIN_PATH;
  const showDeactivatedBanner = isLogin && Boolean(navState?.accountDeactivated || deactivatedReason);
  const add = useMemo<AddAccountSignIn | undefined>(
    () =>
      isLogin
        ? undefined
        : {
            reauthAccountId: reauthAccount?.id ?? reauthAccountId ?? null,
            fromPath,
            account: reauthAccount,
            fromOverlay,
          },
    [fromOverlay, fromPath, isLogin, reauthAccount, reauthAccountId],
  );
  const methodAllowed = (method: StepUpAllowedMethod) =>
    !allowedMethods || allowedMethods.includes(method);
  const ids = isLogin
    ? { email: 'login-email', password: 'login-password', code: 'login-mfa-code', recovery: 'login-mfa-recovery-code' }
    : {
        email: `${fieldPrefix}-email`,
        password: `${fieldPrefix}-password`,
        code: `${fieldPrefix}-mfa-code`,
        recovery: `${fieldPrefix}-mfa-recovery-code`,
      };

  const [email, setEmail] = useState(() => reauthAccount?.user.email ?? '');
  const [password, setPassword] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [checkingSession, setCheckingSession] = useState(false);
  const [errorBanner, setErrorBanner] = useState<LoginErrorBanner | null>(() => {
    if (!isLogin) {
      return initialError ? { tone: 'destructive', message: initialError, isUncertainOutcome: false } : null;
    }
    const oauthError = searchParams.get('oauth_error');
    const message = getOAuthErrorMessage(oauthError);
    return message ? { tone: 'destructive', message, isUncertainOutcome: false } : null;
  });
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [needsVerification, setNeedsVerification] = useState(false);
  const [resending, setResending] = useState(false);
  const [resendDone, setResendDone] = useState(false);

  const [mfaChallenge, setMfaChallenge] = useState<{ token?: string; viaCookie?: boolean } | null>(() => {
    if (!isLogin) return startWithMfa ? { viaCookie: true } : null;
    return searchParams.get('mfa') === 'pending' ? { viaCookie: true } : null;
  });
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
    () =>
      mfaChallenge ?? (isLogin && mfaPending && !oauthAutoMfaDismissed ? { viaCookie: true } : null),
    [isLogin, mfaChallenge, mfaPending, oauthAutoMfaDismissed],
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
    // Add and re-auth pages own their address bar (`/accounts/add?mfa=…&oauth_error=…`).
    if (!isLogin) return;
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
  }, [isLogin, navigate, searchParams, setSearchParams]);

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
      !isLogin ||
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
    isLogin,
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

  /** Add mode: an add-mode refusal the page handles itself (limit, stale list, step-up). */
  const handledByPage = (err: unknown): boolean =>
    !isLogin && err instanceof ApiError && onAddModeError?.(err) === true;

  /**
   * Add mode, right before credentials go out: the guards before account operations, then a
   * fresh bootstrap that must still show multi-account on for this tab's identity (A14).
   */
  const prepareAddSubmit = async (): Promise<boolean> => {
    // A plain sign-in also runs the guards first (the legacy offline move, ADR 3.10.6).
    if (isLogin) return beforeAccountOperation({ operation: 'sign_in' });
    const proceed = await beforeAccountOperation({
      operation: reauthAccount ? 'reauth' : 'add',
      accountId: reauthAccount?.id ?? null,
    });
    if (!proceed) return false;
    const availability = await checkAddAccountAvailable();
    if (availability === 'available') return true;
    if (!mountedRef.current) return false;
    if (availability === 'disabled') {
      setErrorBanner({ tone: 'destructive', message: ADD_ACCOUNT_DISABLED_MESSAGE, isUncertainOutcome: false });
    } else if (availability === 'unreachable') {
      setErrorBanner({ tone: 'destructive', message: ADD_ACCOUNT_UNREACHABLE_MESSAGE, isUncertainOutcome: false });
    }
    // `identity_changed`: the transition overlay takes over.
    return false;
  };

  const handleCheckSessionStatus = async () => {
    if (sessionCheckGuardRef.current) return;
    sessionCheckGuardRef.current = true;
    setCheckingSession(true);
    try {
      const resolvedUser = await refreshUser({ forceRefresh: true });
      if (!mountedRef.current) return;
      if (resolvedUser && isLogin) {
        navigate(redirectTarget, { replace: true });
        return;
      }
      // Add mode: an account that was added reloads the tab; this one is still in place.
      setErrorBanner({
        tone: 'warning',
        message: isLogin
          ? 'No active session was found yet. Your connection may still be unstable—submit again when ready.'
          : 'The account was not added yet. Your connection may still be unstable—submit again when ready.',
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
      if (!(await prepareAddSubmit())) return;
      const optResp = await beginPasskeyLogin(
        add ? { reauthAccountId: add.reauthAccountId, accountOverlay: add.fromOverlay } : undefined,
      );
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
      const payload = {
        challenge_id: optResp.challenge_id,
        credential: serializeCredentialToJSON(credential),
      };
      if (add) {
        // Reloads the tab as the account, or unblocks it in place (the overlay's switch back).
        await finishPasskeyAccountEntry(payload, attemptId, add);
        return;
      }
      const authResp = await finishPasskeyLogin(payload, { attemptId });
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
      let finalErr: unknown = err;
      if (isLogin) {
        try {
          await reconcilePasskeyLogin(attemptId, err);
          if (!mountedRef.current) return;
          navigate(redirectTarget, { replace: true });
          return;
        } catch (reconcileErr) {
          finalErr = reconcileErr;
        }
      }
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
      if (handledByPage(finalErr)) return;
      applyPresentedError(finalErr);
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
    if (isLogin) clearDeactivatedFlag?.();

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
      if (!(await prepareAddSubmit())) return;
      const outcome = await login(email, password, add);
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
      // Add mode: the tab reloads as the new account (ADR 3.9.4).
      if (isLogin) navigate(redirectTarget, { replace: true });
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
      if (handledByPage(err)) return;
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
      if (!(await prepareAddSubmit())) return;
      await completeMfaLogin({
        mfaChallengeToken: activeMfaChallenge.token,
        code: factorMode === 'totp' ? trimmed : undefined,
        recoveryCode: factorMode === 'recovery' ? trimmed : undefined,
        add,
      });
      if (!mountedRef.current) return;
      if (isLogin) navigate(redirectTarget, { replace: true });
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
      if (handledByPage(err)) return;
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
    if (isLogin) clearDeactivatedFlag?.();
    setGoogleBusy(true);
    try {
      if (!(await prepareAddSubmit())) {
        if (mountedRef.current) setGoogleBusy(false);
        return;
      }
      const start = add
        ? await startGoogleOAuth(
            {
              intent: 'add_account',
              // The Google callback lands here; a page the new account may not open goes home.
              redirect_after:
                safeReturnPath(
                  landingAfterSwitch(fromPath, reauthAccount?.user ?? { role: 'user' }, reauthAccount),
                ) ?? DEFAULT_AFTER_LOGIN_PATH,
              reauth_account_id: add.reauthAccountId ?? null,
            },
            { accountOverlay: add.fromOverlay },
          )
        : await startGoogleOAuth({
            intent: 'login',
            redirect_after: redirectTarget,
          });
      if (!mountedRef.current) return;
      // A 2FA step after Google must repeat the re-auth target (see `googleReauthTarget.ts`).
      if (add) rememberGoogleReauthTarget(add.reauthAccountId ?? null);
      redirectToOAuthAuthorizeUrl(start.authorize_url);
    } catch (err) {
      if (!mountedRef.current) return;
      setGoogleBusy(false);
      if (handledByPage(err)) return;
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
  const showPassword = methodAllowed('password');
  const showPasskey = passkeyCap.supported && methodAllowed('passkey');
  const showGoogle = Boolean(googleOAuthEnabled) && methodAllowed('google_oauth');

  if (activeMfaChallenge) {
    return (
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
        {isLogin && authPhase === 'recovering_session' ? (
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
            id={ids.code}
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
            id={ids.recovery}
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
    );
  }

  return (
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

      {isLogin && authPhase === 'recovering_session' ? (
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

      {showPassword ? (
        <>
          <TextInput
            id={ids.email}
            type="email"
            autoComplete={isLogin ? 'username webauthn' : 'username'}
            spellCheck={false}
            label="Email"
            required
            readOnly={Boolean(reauthAccount)}
            placeholder="you@example.com"
            value={email}
            onFocus={isLogin ? startConditionalPasskey : undefined}
            onChange={(e) => setEmail(e.target.value)}
            error={fieldErrors.email}
          />

          <TextInput
            id={ids.password}
            type="password"
            autoComplete="current-password"
            label="Password"
            required
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            error={fieldErrors.password}
          />

          {mode === 'reauth' ? null : (
            <div className="flex items-center justify-between text-xs">
              <Link
                to="/forgot-password"
                className="ui-flex min-h-control-lg ui-items-center text-muted underline md:min-h-7"
              >
                Forgot password?
              </Link>
              {isLogin ? (
                <Link
                  to={withNextParam('/register', returnPath)}
                  className="ui-flex min-h-control-lg ui-items-center text-muted underline md:min-h-7"
                >
                  Need an account? Register
                </Link>
              ) : null}
            </div>
          )}

          <Button
            type="submit"
            size="lg"
            loading={submitting}
            disabled={submitDisabled}
            className="mt-2"
          >
            {cooldown.isCoolingDown
              ? `Wait ${cooldown.remainingSeconds}s`
              : mode === 'reauth'
                ? 'Continue'
                : 'Sign in'}
          </Button>
        </>
      ) : null}

      {showPasskey ? (
        <Button
          type="button"
          variant="secondary"
          size="lg"
          loading={passkeyBusy}
          disabled={isFormBusy || googleBusy || cooldown.isCoolingDown}
          onClick={() => void handlePasskeySignIn()}
        >
          <KeyRound className="size-ext-16" aria-hidden="true" />
          {mode === 'reauth' ? 'Use a passkey' : 'Sign in with passkey'}
        </Button>
      ) : null}

      {showGoogle ? (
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

      {mode === 'reauth' ? null : (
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
      )}
    </form>
  );
}

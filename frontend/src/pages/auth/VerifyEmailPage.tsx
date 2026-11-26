import { useEffect, useRef, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { TextInput } from '../../components/ui/FormFields';
import { useRateLimitCooldown } from '../../hooks/useRateLimitCooldown';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { guardImeEnterSubmit, presentAuthError } from '../../lib/formGuards';
import {
  clearRememberedAuthReturnPath,
  peekRememberedAuthReturnPath,
  readNextParam,
  removeQueryParamFromAddressBar,
  withNextParam,
} from '../../lib/redirect';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validateEmail } from '../../lib/validation';

export function VerifyEmailPage() {
  useDocumentTitle('Email verification');
  const [searchParams] = useSearchParams();
  // Read once: the token is removed from the address bar right after (BUG-12).
  const [token] = useState(() => searchParams.get('token')?.trim() ?? '');
  // `next` from the sign-up page, or the path remembered at sign-up for the e-mail link.
  const [returnPath] = useState(() => readNextParam(searchParams) ?? peekRememberedAuthReturnPath());
  const signInPath = withNextParam('/login', returnPath);

  const [status, setStatus] = useState<'idle' | 'verifying' | 'verified' | 'error'>(
    token ? 'verifying' : 'idle',
  );
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [resendEmail, setResendEmail] = useState('');
  const [resendError, setResendError] = useState<string | null>(null);
  const [resendBanner, setResendBanner] = useState<{
    tone: 'warning' | 'destructive';
    message: string;
  } | null>(null);
  const [resending, setResending] = useState(false);
  const [resendSent, setResendSent] = useState(false);

  const submitGuardRef = useRef(false);
  const mountedRef = useRef(true);
  const cooldown = useRateLimitCooldown();

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      submitGuardRef.current = false;
    };
  }, []);

  useEffect(() => {
    if (token) removeQueryParamFromAddressBar('token');
  }, [token]);

  // React StrictMode runs effects twice in development; the single-use token must only be submitted once.
  const verification = useRef<{ token: string; promise: Promise<void> } | null>(null);
  useEffect(() => {
    if (!token) return;
    if (verification.current?.token !== token) {
      verification.current = {
        token,
        promise: apiFetch<unknown>('/api/v1/auth/verify-email', {
          method: 'POST',
          body: { token },
          skipAuthRedirect: true,
        }).then(() => undefined),
      };
    }
    let active = true;
    verification.current.promise.then(
      () => {
        clearRememberedAuthReturnPath();
        if (active) setStatus('verified');
      },
      (err: unknown) => {
        if (active) {
          setStatus('error');
          setErrorMsg(getFriendlyErrorMessage(err));
        }
      },
    );
    return () => {
      active = false;
    };
  }, [token]);

  const handleResend = async (e: FormEvent) => {
    e.preventDefault();
    if (submitGuardRef.current || cooldown.isCoolingDown) {
      return;
    }
    const err = validateEmail(resendEmail);
    if (err) {
      setResendError(err);
      return;
    }
    setResendError(null);
    setResendBanner(null);
    submitGuardRef.current = true;
    setResending(true);
    try {
      await apiFetch('/api/v1/auth/resend-verification', {
        method: 'POST',
        body: { email: resendEmail.trim() },
        skipAuthRedirect: true,
      });
      if (!mountedRef.current) return;
      setResendSent(true);
    } catch (apiErr) {
      if (!mountedRef.current) return;
      const presented = presentAuthError(apiErr);
      if (presented.retryAfterSeconds !== null) {
        cooldown.startCooldown(presented.retryAfterSeconds);
      }
      setResendBanner({
        tone: presented.tone,
        message: presented.message,
      });
    } finally {
      submitGuardRef.current = false;
      if (mountedRef.current) {
        setResending(false);
      }
    }
  };

  const resendBannerMessage =
    resendBanner && cooldown.isCoolingDown
      ? `${resendBanner.message} You can retry in ${cooldown.remainingSeconds}s.`
      : resendBanner?.message;

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title text-2xl!">Verify email</h1>

        {status === 'verifying' ? (
          <Alert tone="info" className="mt-4">
            Verifying your account activation link...
          </Alert>
        ) : null}

        {status === 'verified' ? (
          <>
            <Alert tone="success" className="mt-4">
              Your email has been verified. You can now sign in.
            </Alert>
            <div className="mt-6">
              <Link to={signInPath} className="btn btn-primary">
                Sign in now
              </Link>
            </div>
          </>
        ) : null}

        {status === 'error' && errorMsg ? (
          <Alert tone="destructive" className="mt-4">
            {errorMsg}
          </Alert>
        ) : null}

        {status !== 'verified' && status !== 'verifying' ? (
          <form
            className="form-stack mt-6"
            onSubmit={handleResend}
            onKeyDown={guardImeEnterSubmit}
            noValidate
          >
            <p className="m-0! text-sm text-muted">
              Did not receive the email, or has the link expired? Enter your registered email to
              receive a new link.
            </p>
            {resendBannerMessage ? (
              <Alert tone={resendBanner?.tone ?? 'destructive'}>{resendBannerMessage}</Alert>
            ) : null}
            {resendSent ? (
              <Alert tone="success">
                If the email exists and is not verified, a new link has been sent.
              </Alert>
            ) : null}
            <TextInput
              id="resend-email"
              type="email"
              autoComplete="email"
              label="Email"
              required
              value={resendEmail}
              onChange={(e) => setResendEmail(e.target.value)}
              error={resendError ?? undefined}
            />
            <Button type="submit" loading={resending} disabled={cooldown.isCoolingDown}>
              {cooldown.isCoolingDown
                ? `Wait ${cooldown.remainingSeconds}s`
                : 'Resend verification email'}
            </Button>
          </form>
        ) : null}
      </Card>
    </div>
  );
}

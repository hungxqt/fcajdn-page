import { useEffect, useRef, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { TextInput } from '../../components/ui/FormFields';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validateEmail } from '../../lib/validation';

export function VerifyEmailPage() {
  useDocumentTitle('Email verification');
  const [searchParams] = useSearchParams();
  const token = searchParams.get('token')?.trim() ?? '';

  const [status, setStatus] = useState<'idle' | 'verifying' | 'verified' | 'error'>(
    token ? 'verifying' : 'idle',
  );
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [resendEmail, setResendEmail] = useState('');
  const [resendError, setResendError] = useState<string | null>(null);
  const [resending, setResending] = useState(false);
  const [resendSent, setResendSent] = useState(false);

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
      () => { if (active) setStatus('verified'); },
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
    const err = validateEmail(resendEmail);
    if (err) {
      setResendError(err);
      return;
    }
    setResendError(null);
    setResending(true);
    try {
      await apiFetch('/api/v1/auth/resend-verification', {
        method: 'POST',
        body: { email: resendEmail.trim() },
        skipAuthRedirect: true,
      });
      setResendSent(true);
    } catch (apiErr) {
      setResendError(getFriendlyErrorMessage(apiErr));
    } finally {
      setResending(false);
    }
  };

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title text-2xl!">
          Verify email
        </h1>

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
              <Link to="/login" className="btn btn-primary">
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
          <form className="form-stack mt-6" onSubmit={handleResend} noValidate>
            <p className="text-sm text-muted m-0!">
              Did not receive the email, or has the link expired? Enter your registered email to receive a new link.
            </p>
            {resendSent ? (
              <Alert tone="success">
                If the email exists and is not verified, a new link has been sent.
              </Alert>
            ) : null}
            <TextInput
              id="resend-email"
              type="email"
              label="Email"
              required
              value={resendEmail}
              onChange={(e) => setResendEmail(e.target.value)}
              error={resendError ?? undefined}
            />
            <Button type="submit" loading={resending}>
              Resend verification email
            </Button>
          </form>
        ) : null}
      </Card>
    </div>
  );
}

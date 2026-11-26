import { useEffect, useRef, useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { TextInput } from '../../components/ui/FormFields';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { useRateLimitCooldown } from '../../hooks/useRateLimitCooldown';
import { apiFetch } from '../../lib/api';
import { guardImeEnterSubmit, presentAuthError } from '../../lib/formGuards';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validateEmail } from '../../lib/validation';

export function ForgotPasswordPage() {
  useDocumentTitle('Forgot password');
  const [email, setEmail] = useState('');
  const [emailErr, setEmailErr] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [errorBanner, setErrorBanner] = useState<{
    tone: 'warning' | 'destructive';
    message: string;
  } | null>(null);
  const [submitted, setSubmitted] = useState(false);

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

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (submitGuardRef.current || cooldown.isCoolingDown) {
      return;
    }
    const err = validateEmail(email);
    setEmailErr(err);
    if (err) return;

    setErrorBanner(null);
    submitGuardRef.current = true;
    setSubmitting(true);
    try {
      await apiFetch('/api/v1/auth/forgot-password', {
        method: 'POST',
        body: { email: email.trim() },
        skipAuthRedirect: true,
      });
      if (!mountedRef.current) return;
      setSubmitted(true);
    } catch (apiErr) {
      if (!mountedRef.current) return;
      const presented = presentAuthError(apiErr);
      if (presented.retryAfterSeconds !== null) {
        cooldown.startCooldown(presented.retryAfterSeconds);
      }
      setErrorBanner({
        tone: presented.tone,
        message: presented.message,
      });
    } finally {
      submitGuardRef.current = false;
      if (mountedRef.current) {
        setSubmitting(false);
      }
    }
  };

  const bannerMessage =
    errorBanner && cooldown.isCoolingDown
      ? `${errorBanner.message} You can retry in ${cooldown.remainingSeconds}s.`
      : errorBanner?.message;

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title text-2xl!">Forgot password</h1>
        <p className="page-subtitle">Enter your email to receive password reset instructions.</p>
        <p className="mt-2 text-xs text-muted-foreground">
          Signed up with Google and never set a password? Sign in with Google first, then add a
          password from Account settings.
        </p>

        {submitted ? (
          <>
            <Alert tone="success" className="mt-4">
              If the email address is valid and exists in our system, a password reset link has
              been sent to your inbox.
            </Alert>
            <div className="mt-6">
              <Link to="/login" className="btn btn-primary">
                Back to sign in
              </Link>
            </div>
          </>
        ) : (
          <form
            className="form-stack mt-6"
            onSubmit={handleSubmit}
            onKeyDown={guardImeEnterSubmit}
            noValidate
          >
            {bannerMessage ? (
              <Alert tone={errorBanner?.tone ?? 'destructive'}>{bannerMessage}</Alert>
            ) : null}
            <TextInput
              id="forgot-email"
              type="email"
              autoComplete="email"
              label="Email"
              required
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              error={emailErr ?? undefined}
            />
            <Button type="submit" loading={submitting} disabled={cooldown.isCoolingDown}>
              {cooldown.isCoolingDown
                ? `Wait ${cooldown.remainingSeconds}s`
                : 'Send password reset request'}
            </Button>
            <Link
              to="/login"
              className="ui-flex min-h-control-lg ui-items-center text-xs text-subtle underline md:min-h-7"
            >
              Back to sign in
            </Link>
          </form>
        )}
      </Card>
    </div>
  );
}

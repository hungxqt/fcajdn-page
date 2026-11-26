import { useEffect, useRef, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { TextInput } from '../../components/ui/FormFields';
import { Button } from '../../components/ui/Button';
import { Input } from '../../components/ui/Input';
import { Label } from '../../components/ui/Label';
import { Alert } from '../../components/ui/Alert';
import { useAuth } from '../../context/AuthContext';
import { useRateLimitCooldown } from '../../hooks/useRateLimitCooldown';
import { startGoogleOAuth } from '../../lib/api';
import { extractFieldErrors, getOAuthErrorMessage } from '../../lib/errors';
import { guardImeEnterSubmit, presentAuthError } from '../../lib/formGuards';
import { redirectToOAuthAuthorizeUrl } from '../../lib/oauthRedirect';
import { DEFAULT_AFTER_LOGIN_PATH, readNextParam, rememberAuthReturnPath, withNextParam } from '../../lib/redirect';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validateEmail, validateName, validatePassword } from '../../lib/validation';

export function RegisterPage() {
  useDocumentTitle('Sign up');
  const { register, googleOAuthEnabled } = useAuth();
  const [searchParams, setSearchParams] = useSearchParams();
  const [googleSubmitting, setGoogleSubmitting] = useState(false);
  // Read once: the `oauth_error` cleanup below rewrites the query but keeps `next`.
  const [returnPath] = useState(() => readNextParam(searchParams));

  const [name, setName] = useState('');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [subscribe, setSubscribe] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [errorBanner, setErrorBanner] = useState<{
    tone: 'warning' | 'destructive';
    message: string;
  } | null>(() => {
    const oauthError = searchParams.get('oauth_error');
    const message = getOAuthErrorMessage(oauthError);
    return message ? { tone: 'destructive', message } : null;
  });
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [registeredEmail, setRegisteredEmail] = useState<string | null>(null);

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
    if (!searchParams.has('oauth_error')) return;
    const next = new URLSearchParams(searchParams);
    next.delete('oauth_error');
    setSearchParams(next, { replace: true });
  }, [searchParams, setSearchParams]);

  const handleGoogleSignUp = async () => {
    if (submitting || googleSubmitting || cooldown.isCoolingDown) return;
    setErrorBanner(null);
    setGoogleSubmitting(true);
    try {
      const start = await startGoogleOAuth({
        intent: 'register',
        redirect_after: returnPath ?? DEFAULT_AFTER_LOGIN_PATH,
      });
      if (!mountedRef.current) return;
      redirectToOAuthAuthorizeUrl(start.authorize_url);
    } catch (err) {
      if (!mountedRef.current) return;
      setGoogleSubmitting(false);
      const presented = presentAuthError(err);
      if (presented.retryAfterSeconds !== null) {
        cooldown.startCooldown(presented.retryAfterSeconds);
      }
      setErrorBanner({
        tone: presented.tone,
        message: presented.message,
      });
    }
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (submitGuardRef.current || cooldown.isCoolingDown) {
      return;
    }
    setErrorBanner(null);

    const localErrs: Record<string, string> = {};
    const nameErr = validateName(name);
    if (nameErr) localErrs.name = nameErr;
    const emailErr = validateEmail(email);
    if (emailErr) localErrs.email = emailErr;
    const pwErr = validatePassword(password);
    if (pwErr) localErrs.password = pwErr;

    setFieldErrors(localErrs);
    if (Object.keys(localErrs).length > 0) return;

    submitGuardRef.current = true;
    setSubmitting(true);
    try {
      await register({
        name,
        email,
        password,
        subscribe_event_announcements: subscribe,
      });
      // The verification e-mail link cannot carry `next`; keep it for the verify page.
      rememberAuthReturnPath(returnPath);
      if (!mountedRef.current) return;
      setRegisteredEmail(email.trim());
    } catch (err) {
      if (!mountedRef.current) return;
      setFieldErrors(extractFieldErrors(err));
      const presented = presentAuthError(err);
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

  if (registeredEmail) {
    return (
      <div className="auth-container">
        <Card>
          <h1 className="page-title text-2xl!">Check your inbox</h1>
          <Alert tone="success" className="mt-4">
            Your registration request for <strong>{registeredEmail}</strong> has been received.
            Open the link in the verification email to activate your account before signing in.
          </Alert>
          <div className="mt-6 flex items-center gap-2">
            <Link to={withNextParam('/login', returnPath)} className="btn btn-primary">
              Go to sign in
            </Link>
            <Link to={withNextParam('/verify-email', returnPath)} className="btn btn-secondary">
              Resend verification email
            </Link>
          </div>
        </Card>
      </div>
    );
  }

  const bannerMessage =
    errorBanner && cooldown.isCoolingDown
      ? `${errorBanner.message} You can retry in ${cooldown.remainingSeconds}s.`
      : errorBanner?.message;

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title text-2xl!">Create an account</h1>
        <p className="page-subtitle">
          Use one account to register for events or submit speaker proposals for each event.
        </p>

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
            id="reg-name"
            autoComplete="name"
            label="Full name"
            required
            placeholder="Alex Nguyen"
            value={name}
            onChange={(e) => setName(e.target.value)}
            error={fieldErrors.name}
          />

          <TextInput
            id="reg-email"
            type="email"
            autoComplete="email"
            label="Email"
            required
            placeholder="you@example.com"
            value={email}
            onChange={(e) => setEmail(e.target.value)}
            error={fieldErrors.email}
          />

          <TextInput
            id="reg-password"
            type="password"
            autoComplete="new-password"
            label="Password"
            required
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            error={fieldErrors.password}
            hint="At least 12 characters and no more than 128 characters."
          />

          <div className="flex! items-center! gap-2!">
            <Input
              id="reg-subscribe"
              type="checkbox"
              className="size-7 min-w-7 shrink-0 p-0"
              checked={subscribe}
              onChange={(event) => setSubscribe(event.target.checked)}
            />
            <Label htmlFor="reg-subscribe">
              Receive email notifications when new events are published
            </Label>
          </div>

          <Button
            type="submit"
            size="lg"
            loading={submitting}
            disabled={googleSubmitting || cooldown.isCoolingDown}
            className="mt-2"
          >
            {cooldown.isCoolingDown ? `Wait ${cooldown.remainingSeconds}s` : 'Register'}
          </Button>

          {googleOAuthEnabled ? (
            <Button
              type="button"
              variant="outline"
              size="lg"
              loading={googleSubmitting}
              disabled={submitting || googleSubmitting || cooldown.isCoolingDown}
              onClick={() => void handleGoogleSignUp()}
            >
              Sign up with Google
            </Button>
          ) : null}

          <p className="text-xs text-muted">
            By creating an account, you agree to our{' '}
            <Link to="/terms" className="underline">
              Terms of Service
            </Link>{' '}
            and{' '}
            <Link to="/privacy" className="underline">
              Privacy Policy
            </Link>
            .
          </p>

          <div className="text-xs text-subtle">
            Already have an account?{' '}
            <Link
              to={withNextParam('/login', returnPath)}
              className="ui-flex min-h-control-lg ui-items-center font-medium text-primary underline md:min-h-7"
            >
              Sign in now
            </Link>
          </div>
        </form>
      </Card>
    </div>
  );
}

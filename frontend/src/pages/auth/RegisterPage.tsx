import { useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { TextInput } from '../../components/ui/FormFields';
import { Button } from '../../components/ui/Button';
import { Input } from '../../components/ui/Input';
import { Label } from '../../components/ui/Label';
import { Alert } from '../../components/ui/Alert';
import { useAuth } from '../../context/AuthContext';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validateEmail, validateName, validatePassword } from '../../lib/validation';

export function RegisterPage() {
  useDocumentTitle('Sign up');
  const { register } = useAuth();

  const [name, setName] = useState('');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [subscribe, setSubscribe] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [registeredEmail, setRegisteredEmail] = useState<string | null>(null);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);

    const localErrs: Record<string, string> = {};
    const nameErr = validateName(name);
    if (nameErr) localErrs.name = nameErr;
    const emailErr = validateEmail(email);
    if (emailErr) localErrs.email = emailErr;
    const pwErr = validatePassword(password);
    if (pwErr) localErrs.password = pwErr;

    setFieldErrors(localErrs);
    if (Object.keys(localErrs).length > 0) return;

    setSubmitting(true);
    try {
      await register({
        name,
        email,
        password,
        subscribe_event_announcements: subscribe,
      });
      setRegisteredEmail(email.trim());
    } catch (err) {
      setFieldErrors(extractFieldErrors(err));
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  if (registeredEmail) {
    return (
      <div className="auth-container">
        <Card>
          <h1 className="page-title text-2xl!">
            Check your inbox
          </h1>
          <Alert tone="success" className="mt-4">
            Your registration request for <strong>{registeredEmail}</strong> has been received. Open the link in the verification email to activate your account before signing in.
          </Alert>
          <div className="flex items-center gap-2 mt-6">
            <Link to="/login" className="btn btn-primary">
              Go to sign in
            </Link>
            <Link to="/verify-email" className="btn btn-secondary">
              Resend verification email
            </Link>
          </div>
        </Card>
      </div>
    );
  }

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title text-2xl!">
          Create an account
        </h1>
        <p className="page-subtitle">
          Use one account to register for events or submit speaker proposals for each event.
        </p>

        <form className="form-stack mt-6" onSubmit={handleSubmit} noValidate>
          {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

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

          <Button type="submit" size="lg" loading={submitting} className="mt-2">
            Register
          </Button>

          <div className="text-xs text-subtle">
            Already have an account?{' '}
            <Link to="/login" className="ui-flex min-h-control-lg ui-items-center text-primary font-medium underline md:min-h-7">
              Sign in now
            </Link>
          </div>
        </form>
      </Card>
    </div>
  );
}

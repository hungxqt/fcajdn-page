import { useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { TextInput } from '../../components/ui/FormFields';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { validateEmail } from '../../lib/validation';

export function ForgotPasswordPage() {
  useDocumentTitle('Forgot password');
  const [email, setEmail] = useState('');
  const [emailErr, setEmailErr] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [submitted, setSubmitted] = useState(false);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const err = validateEmail(email);
    setEmailErr(err);
    if (err) return;

    setErrorMsg(null);
    setSubmitting(true);
    try {
      await apiFetch('/api/v1/auth/forgot-password', {
        method: 'POST',
        body: { email: email.trim() },
        skipAuthRedirect: true,
      });
      setSubmitted(true);
    } catch (apiErr) {
      setErrorMsg(getFriendlyErrorMessage(apiErr));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title text-2xl!">
          Forgot password
        </h1>
        <p className="page-subtitle">
          Enter your email to receive password reset instructions.
        </p>

        {submitted ? (
          <>
            <Alert tone="success" className="mt-4">
              If the email address is valid and exists in our system, a password reset link has been sent to your inbox.
            </Alert>
            <div className="mt-6">
              <Link to="/login" className="btn btn-primary">
                Back to sign in
              </Link>
            </div>
          </>
        ) : (
          <form className="form-stack mt-6" onSubmit={handleSubmit} noValidate>
            {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}
            <TextInput
              id="forgot-email"
              type="email"
              label="Email"
              required
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              error={emailErr ?? undefined}
            />
            <Button type="submit" loading={submitting}>
              Send password reset request
            </Button>
            <Link to="/login" className="ui-flex min-h-control-lg ui-items-center text-xs text-subtle underline md:min-h-7">
              Back to sign in
            </Link>
          </form>
        )}
      </Card>
    </div>
  );
}

import { useState, type FormEvent } from 'react';
import { CheckCircle2, MailQuestion } from 'lucide-react';
import { useAuth } from '../../context/AuthContext';
import { requestEmailOwnershipVerification } from '../../lib/api';
import {
  extractFieldErrors,
  getFriendlyErrorMessage,
  parseStepUpRequiredError,
  type StepUpRequiredDetails,
} from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import type { EmailOwnershipPolicyView } from '../../types/api';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { TextInput } from '../ui/FormFields';
import { StepUpModal } from './StepUpModal';

export interface EmailOwnershipSectionProps {
  stepUpError?: string | null;
  policy?: EmailOwnershipPolicyView | null;
  policyLoading?: boolean;
  policyError?: string | null;
  onRetryPolicy?: () => void;
}

function getCombinedPolicySummary(policy: EmailOwnershipPolicyView): string {
  const resetReq = policy.require_email_ownership_for_password_reset;
  const eventReq = policy.require_email_ownership_for_event_emails;

  if (resetReq && eventReq) {
    return 'Email ownership verification is currently required for both password recovery and event notification emails.';
  }
  if (!resetReq && eventReq) {
    return 'Email ownership verification is still required for event notification emails, but not for password recovery.';
  }
  if (resetReq && !eventReq) {
    return 'Email ownership verification is still required for password recovery, but not for event notification emails.';
  }
  return 'Email ownership verification is currently optional for both password recovery and event notification emails. You can still verify your email ownership below at any time.';
}

export function EmailOwnershipSection({
  stepUpError = null,
  policy = null,
  policyLoading = false,
  policyError = null,
  onRetryPolicy,
}: EmailOwnershipSectionProps) {
  const { user } = useAuth();
  const [currentPassword, setCurrentPassword] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [successMsg, setSuccessMsg] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState(stepUpError);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [stepUpDetails, setStepUpDetails] = useState<StepUpRequiredDetails | null>(null);

  if (!user) return null;

  const ownership = user.email_ownership ?? { status: 'unproven' as const, verified_at: null };
  const isProven = ownership.status === 'proven';

  const executeRequestOwnership = async (afterStepUp = false) => {
    setFieldErrors({});
    setSubmitting(true);
    try {
      const res = await requestEmailOwnershipVerification(
        currentPassword ? { current_password: currentPassword } : {},
      );
      setCurrentPassword('');
      setSuccessMsg(
        res.message ||
          'If the request is valid, email ownership verification instructions will be sent to your registered email address.',
      );
    } catch (err) {
      const stepUp = parseStepUpRequiredError(err);
      if (stepUp && !afterStepUp) {
        setStepUpDetails(stepUp);
        return;
      }
      setFieldErrors(extractFieldErrors(err));
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setSuccessMsg(null);
    setErrorMsg(null);

    await executeRequestOwnership();
  };

  return (
    <>
    <Card id="email-ownership">
      <div className="flex items-start justify-between gap-3 flex-wrap">
        <div>
          <h2 className="section-title mb-0-5!">
            Email ownership
          </h2>
          <p className="m-0! wrap-anywhere text-sm text-subtle">
            Confirm that you directly control the inbox for {user.email}. This status is separate
            from account verification for sign-in.
          </p>
        </div>

        <Badge tone={isProven ? 'ink' : 'neutral'}>
          {isProven ? (
            <>
              <CheckCircle2 size={13} aria-hidden="true" />
              <span>Email ownership verified</span>
            </>
          ) : (
            <>
              <MailQuestion size={13} aria-hidden="true" />
              <span>Email ownership not verified</span>
            </>
          )}
        </Badge>
      </div>

      {errorMsg ? <Alert tone="destructive" className="mt-4">{errorMsg}</Alert> : null}

      {policyError && !policy ? (
        <Alert
          tone="warning"
          title="Could not load the applicable policy"
          className="mt-4"
          action={
            onRetryPolicy ? (
              <Button size="sm" variant="secondary" onClick={onRetryPolicy}>
                Try again
              </Button>
            ) : undefined
          }
        >
          {policyError} We cannot currently determine whether email ownership verification is
          required for password recovery or event notification emails.
        </Alert>
      ) : null}

      {isProven ? (
        <div className="mt-4 flex flex-col gap-2 text-sm text-muted">
          {ownership.verified_at ? (
            <span>Verified on {formatEventDateTime(ownership.verified_at)}.</span>
          ) : (
            <span>Email ownership verified.</span>
          )}
          <span className="text-xs text-subtle">
            You meet the email ownership requirement for password recovery and event notification
            emails, regardless of the current admin policy.
          </span>
        </div>
      ) : (
        <div className="mt-4 flex flex-col gap-4">
          {policy ? (
            <Alert tone="info">
              <div className="flex flex-col gap-2">
                <div>
                  Your account is activated for sign-in, but there is no proof that you control
                  this inbox. Email ownership verification does not prevent standard event
                  registration actions.
                </div>
                <ul className="ui-m-0 ps-7">
                  <li>
                    <strong>Password recovery by email:</strong>{' '}
                    {policy.require_email_ownership_for_password_reset
                      ? 'Required — verify your email ownership before you can reset your password by email.'
                      : 'Optional — the admin currently allows verified accounts to recover passwords by email without email ownership verification.'}
                  </li>
                  <li>
                    <strong>Event notification emails:</strong>{' '}
                    {policy.require_email_ownership_for_event_emails
                      ? 'Required — you will not receive event notification emails until you verify your email ownership.'
                      : 'Optional — verified accounts with notifications enabled can receive event notification emails without email ownership verification.'}
                  </li>
                </ul>
                <div>{getCombinedPolicySummary(policy)}</div>
              </div>
            </Alert>
          ) : !policyError ? (
            <Alert tone="info">
              {policyLoading
                ? 'Checking the policy for password recovery and event notification emails...'
                : 'Your account is activated for sign-in, but there is no proof that you control this inbox. You can still request an email ownership verification link below.'}
            </Alert>
          ) : null}

          <form className="form-stack" onSubmit={handleSubmit} noValidate>
            {successMsg ? <Alert tone="success">{successMsg}</Alert> : null}

            {user.has_password ? (
              <TextInput
                id="ownership-current-password"
                type="password"
                autoComplete="current-password"
                label="Current password to verify this request"
                required
                value={currentPassword}
                onChange={(e) => setCurrentPassword(e.target.value)}
                error={fieldErrors.current_password}
                hint="The verification link will be sent to the account's current email address."
              />
            ) : null}

            <div className="flex justify-end">
              <Button type="submit" loading={submitting}>
                Send email ownership verification link
              </Button>
            </div>
          </form>
        </div>
      )}
    </Card>
    {stepUpDetails ? (
      <StepUpModal
        open
        action={stepUpDetails.action}
        allowedMethods={stepUpDetails.allowedMethods}
        onClose={() => setStepUpDetails(null)}
        onVerified={async () => {
          setStepUpDetails(null);
          await executeRequestOwnership(true);
        }}
      />
    ) : null}
    </>
  );
}

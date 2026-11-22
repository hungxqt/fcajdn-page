import { useState, type FormEvent } from 'react';
import { CheckCircle2, MailQuestion } from 'lucide-react';
import { useAuth } from '../../context/AuthContext';
import { useI18n, type MessageKey } from '../../i18n/I18nContext';
import { requestEmailOwnershipVerification } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import type { EmailOwnershipPolicyView } from '../../types/api';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { TextInput } from '../ui/FormFields';

export interface EmailOwnershipSectionProps {
  policy?: EmailOwnershipPolicyView | null;
  policyLoading?: boolean;
  policyError?: string | null;
  onRetryPolicy?: () => void;
}

function getCombinedPolicySummaryKey(policy: EmailOwnershipPolicyView): MessageKey {
  const resetReq = policy.require_email_ownership_for_password_reset;
  const eventReq = policy.require_email_ownership_for_event_emails;

  if (resetReq && eventReq) {
    return 'me.account.emailOwnership.combinedBothRequired';
  }
  if (!resetReq && eventReq) {
    return 'me.account.emailOwnership.combinedEventOnly';
  }
  if (resetReq && !eventReq) {
    return 'me.account.emailOwnership.combinedResetOnly';
  }
  return 'me.account.emailOwnership.combinedNeitherRequired';
}

export function EmailOwnershipSection({
  policy = null,
  policyLoading = false,
  policyError = null,
  onRetryPolicy,
}: EmailOwnershipSectionProps) {
  const { user } = useAuth();
  const { t } = useI18n();
  const [currentPassword, setCurrentPassword] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [successMsg, setSuccessMsg] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  if (!user) return null;

  const ownership = user.email_ownership ?? { status: 'unproven' as const, verified_at: null };
  const isProven = ownership.status === 'proven';

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setSuccessMsg(null);
    setErrorMsg(null);

    if (!currentPassword) {
      setFieldErrors({ current_password: t('me.account.currentPasswordRequired') });
      return;
    }

    setFieldErrors({});
    setSubmitting(true);
    try {
      const res = await requestEmailOwnershipVerification(currentPassword);
      setCurrentPassword('');
      setSuccessMsg(res.message || t('me.account.emailOwnership.sentFallback'));
    } catch (err) {
      setFieldErrors(extractFieldErrors(err));
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Card id="email-ownership">
      <div className="flex items-start justify-between gap-3 flex-wrap">
        <div>
          <h2 className="section-title heading-compact">
            {t('me.account.emailOwnership.title')}
          </h2>
          <p className="text-sm text-subtle m-0">
            {t('me.account.emailOwnership.subtitle', { email: user.email })}
          </p>
        </div>

        <Badge tone={isProven ? 'ink' : 'neutral'}>
          {isProven ? (
            <>
              <CheckCircle2 size={13} aria-hidden="true" />
              <span>{t('me.account.emailOwnership.badgeProven')}</span>
            </>
          ) : (
            <>
              <MailQuestion size={13} aria-hidden="true" />
              <span>{t('me.account.emailOwnership.badgeUnproven')}</span>
            </>
          )}
        </Badge>
      </div>

      {policyError && !policy ? (
        <Alert
          tone="warning"
          title={t('me.account.emailOwnership.policyLoadTitle')}
          className="mt-4"
          action={
            onRetryPolicy ? (
              <Button size="sm" variant="secondary" onClick={onRetryPolicy}>
                {t('common.retry')}
              </Button>
            ) : undefined
          }
        >
          {t('me.account.emailOwnership.policyLoadBody', { error: policyError })}
        </Alert>
      ) : null}

      {isProven ? (
        <div className="mt-4 flex flex-col gap-2 text-sm text-muted">
          {ownership.verified_at ? (
            <span>
              {t('me.account.emailOwnership.verifiedAt', {
                time: formatEventDateTime(ownership.verified_at),
              })}
            </span>
          ) : (
            <span>{t('me.account.emailOwnership.verifiedFallback')}</span>
          )}
          <span className="text-xs text-subtle">
            {t('me.account.emailOwnership.provenFootnote')}
          </span>
        </div>
      ) : (
        <div className="mt-4 flex flex-col gap-4">
          {policy ? (
            <Alert tone="info">
              <div className="flex flex-col gap-2">
                <div>{t('me.account.emailOwnership.unprovenLead')}</div>
                <ul className="bullet-list">
                  <li>
                    <strong>{t('me.account.emailOwnership.policyResetLabel')}</strong>{' '}
                    {policy.require_email_ownership_for_password_reset
                      ? t('me.account.emailOwnership.policyResetRequired')
                      : t('me.account.emailOwnership.policyResetOptional')}
                  </li>
                  <li>
                    <strong>{t('me.account.emailOwnership.policyEventLabel')}</strong>{' '}
                    {policy.require_email_ownership_for_event_emails
                      ? t('me.account.emailOwnership.policyEventRequired')
                      : t('me.account.emailOwnership.policyEventOptional')}
                  </li>
                </ul>
                <div>{t(getCombinedPolicySummaryKey(policy))}</div>
              </div>
            </Alert>
          ) : !policyError ? (
            <Alert tone="info">
              {policyLoading
                ? t('me.account.emailOwnership.policyChecking')
                : t('me.account.emailOwnership.policyDefaultInfo')}
            </Alert>
          ) : null}

          <form className="form-stack" onSubmit={handleSubmit} noValidate>
            {successMsg ? <Alert tone="success">{successMsg}</Alert> : null}
            {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

            <TextInput
              id="ownership-current-password"
              type="password"
              autoComplete="current-password"
              label={t('me.account.emailOwnership.passwordLabel')}
              required
              value={currentPassword}
              onChange={(e) => setCurrentPassword(e.target.value)}
              error={fieldErrors.current_password}
              hint={t('me.account.emailOwnership.passwordHint')}
            />

            <div className="flex justify-end">
              <Button type="submit" loading={submitting}>
                {t('me.account.emailOwnership.submitBtn')}
              </Button>
            </div>
          </form>
        </div>
      )}
    </Card>
  );
}

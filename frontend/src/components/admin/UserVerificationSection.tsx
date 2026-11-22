import type { ReactNode } from 'react';
import { Link } from 'react-router-dom';
import { MailCheck, MailQuestion, ShieldAlert, ShieldCheck } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { useI18n } from '../../i18n/I18nContext';
import {
  formatAuditSourceLabel,
  formatVerificationMethodLabel,
} from '../../lib/accountVerification';
import { formatEventDateTime } from '../../lib/format';
import type {
  AccountVerificationMethod,
  AdminEmailOwnershipSettingsView,
  AdminUserDetailView,
  VerificationAuditView,
} from '../../types/api';

function AuditDetails({
  audit,
  emptyFallback,
}: {
  audit: VerificationAuditView | null | undefined;
  emptyFallback: ReactNode;
}) {
  const { t } = useI18n();
  if (!audit) {
    return <div className="text-sm text-muted">{emptyFallback}</div>;
  }

  return (
    <dl className="flex flex-col gap-2 text-sm m-0">
      <div className="flex flex-wrap justify-between gap-2">
        <dt className="text-muted">{t('admin.users.verification.auditMethodLabel')}</dt>
        <dd className="font-medium m-0">
          {formatVerificationMethodLabel(audit.method, true)}
        </dd>
      </div>
      <div className="flex flex-wrap justify-between gap-2">
        <dt className="text-muted">{t('admin.users.verification.auditSourceLabel')}</dt>
        <dd className="font-medium m-0">
          {formatAuditSourceLabel(audit.source)}
        </dd>
      </div>
      <div className="flex flex-wrap justify-between gap-2">
        <dt className="text-muted">{t('admin.users.verification.auditTimeLabel')}</dt>
        <dd className="tabular-nums font-medium m-0">
          {formatEventDateTime(audit.verified_at)}
        </dd>
      </div>
      <div className="flex flex-wrap justify-between gap-2">
        <dt className="text-muted">{t('admin.users.verification.auditActorLabel')}</dt>
        <dd className="tabular-nums text-xs m-0 font-mono">
          {audit.actor_user_id ?? t('admin.users.verification.auditActorSystem')}
        </dd>
      </div>
      <div className="flex flex-col gap-1">
        <dt className="text-muted">{t('admin.users.verification.auditReasonLabel')}</dt>
        <dd className="m-0 pre-wrap-break">
          {audit.reason ?? t('admin.users.verification.auditNoReason')}
        </dd>
      </div>
    </dl>
  );
}

export function UserVerificationSection({
  detail,
  verified,
  verificationMethod,
  verifiedAt,
  ownershipProven,
  canVerifyManually,
  policySettings,
  policyError,
  onOpenVerifyModal,
}: {
  detail: AdminUserDetailView;
  verified: boolean;
  verificationMethod: AccountVerificationMethod | string | null;
  verifiedAt: string | null;
  ownershipProven: boolean;
  canVerifyManually: boolean;
  policySettings: AdminEmailOwnershipSettingsView | null;
  policyError: string | null;
  onOpenVerifyModal: (trigger: HTMLButtonElement | null) => void;
}) {
  const { t } = useI18n();
  return (
    <div className="grid-2">
      <Card>
        <h2 className="section-title">{t('admin.users.verification.sectionStatusTitle')}</h2>
        <div className="flex flex-col gap-3">
          <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
            <span className="text-muted">{t('admin.users.verification.rowStatusLabel')}</span>
            <Badge tone={verified ? 'ink' : 'neutral'}>
              {verified ? (
                <ShieldCheck size={13} aria-hidden="true" />
              ) : (
                <ShieldAlert size={13} aria-hidden="true" />
              )}
              <span>
                {verified
                  ? t('admin.users.verification.badgeVerified')
                  : t('admin.users.verification.badgeUnverified')}
              </span>
            </Badge>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
            <span className="text-muted">{t('admin.users.verification.rowMethodLabel')}</span>
            <span className="font-medium">
              {formatVerificationMethodLabel(verificationMethod, verified)}
            </span>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
            <span className="text-muted">{t('admin.users.verification.rowTimeLabel')}</span>
            <span className="tabular-nums font-medium">
              {verifiedAt ? formatEventDateTime(verifiedAt) : t('common.emptyDash')}
            </span>
          </div>

          <hr className="divider divider-compact" />
          <div className="text-xs font-semibold text-subtle uppercase">
            {t('admin.users.verification.auditHeading')}
          </div>
          <AuditDetails
            audit={detail.verification_audit}
            emptyFallback={
              verified
                ? t('admin.users.verification.emptyAuditVerified')
                : t('admin.users.verification.emptyAuditUnverified')
            }
          />

          {canVerifyManually ? (
            <div className="mt-2">
              <Button
                variant="primary"
                size="sm"
                onClick={(e) => onOpenVerifyModal(e.currentTarget)}
              >
                <ShieldCheck size={15} aria-hidden="true" />
                <span>{t('admin.users.verification.verifyAccountBtn')}</span>
              </Button>
            </div>
          ) : null}
        </div>
      </Card>

      <Card>
        <h2 className="section-title">{t('admin.users.verification.ownershipHeading')}</h2>
        <div className="flex flex-col gap-3">
          <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
            <span className="text-muted">{t('admin.users.verification.rowStatusLabel')}</span>
            <Badge tone={ownershipProven ? 'ink' : 'outline'}>
              {ownershipProven ? (
                <MailCheck size={13} aria-hidden="true" />
              ) : (
                <MailQuestion size={13} aria-hidden="true" />
              )}
              <span>
                {ownershipProven
                  ? t('admin.users.verification.ownershipProvenBadge')
                  : t('admin.users.verification.ownershipUnprovenBadge')}
              </span>
            </Badge>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
            <span className="text-muted">{t('admin.users.verification.ownershipTimeLabel')}</span>
            <span className="tabular-nums font-medium">
              {detail.email_ownership?.verified_at
                ? formatEventDateTime(detail.email_ownership.verified_at)
                : t('common.emptyDash')}
            </span>
          </div>

          <Alert tone="info">
            <div>
              {t('admin.users.verification.ownershipPolicyPrefix')}
              <strong>{t('admin.users.verification.ownershipPolicyStrong')}</strong>.{' '}
              {policySettings ? (
                <>
                  {t('admin.users.verification.ownershipPolicyCurrent')}{' '}
                  {policySettings.require_email_ownership_for_password_reset
                    ? t('admin.users.verification.pwdReqOn')
                    : t('admin.users.verification.pwdReqOff')}
                  {policySettings.require_email_ownership_for_event_emails
                    ? t('admin.users.verification.evtReqOn')
                    : t('admin.users.verification.evtReqOff')}{' '}
                  {t('admin.users.verification.adjustAt')}{' '}
                  <Link
                    to="/admin/settings"
                    className="link-underline font-medium"
                  >
                    {t('admin.users.verification.settingsLinkText')}
                  </Link>
                  .
                </>
              ) : policyError ? (
                <>
                  {t('admin.users.verification.policyLoadErrPrefix', { error: policyError })}{' '}
                  <Link
                    to="/admin/settings"
                    className="link-underline font-medium"
                  >
                    {t('admin.users.verification.settingsLinkText')}
                  </Link>
                  .
                </>
              ) : (
                <>
                  {t('admin.users.verification.policyUnknownFallback')}{' '}
                  <Link
                    to="/admin/settings"
                    className="link-underline font-medium"
                  >
                    {t('admin.users.verification.settingsLinkText')}
                  </Link>
                  .
                </>
              )}
            </div>
          </Alert>

          <hr className="divider divider-compact" />
          <div className="text-xs font-semibold text-subtle uppercase">
            {t('admin.users.verification.ownershipAuditHeading')}
          </div>
          <AuditDetails
            audit={detail.ownership_audit}
            emptyFallback={t('admin.users.verification.ownershipAuditEmpty')}
          />
        </div>
      </Card>
    </div>
  );
}

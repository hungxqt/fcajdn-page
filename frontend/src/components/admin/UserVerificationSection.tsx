import type { ReactNode } from "react";
import { Link } from "react-router-dom";
import {
  MailCheck,
  MailQuestion,
  ShieldAlert,
  ShieldCheck,
} from "lucide-react";
import { Alert } from "../ui/Alert";
import { Button } from "../ui/Button";
import { Badge, Card } from "../ui/Card";
import {
  formatAuditSourceLabel,
  formatVerificationMethodLabel,
} from "../../lib/accountVerification";
import { formatEventDateTime } from "../../lib/format";
import type {
  AccountVerificationMethod,
  AdminEmailOwnershipSettingsView,
  AdminUserDetailView,
  VerificationAuditView,
} from "../../types/api";

function AuditDetails({
  audit,
  emptyFallback,
}: {
  audit: VerificationAuditView | null | undefined;
  emptyFallback: ReactNode;
}) {
  if (!audit) {
    return <div className="text-sm text-muted">{emptyFallback}</div>;
  }

  return (
    <dl className="ui-m-0 ui-flex-col ui-gap-2 text-sm">
      <div className="ui-flex ui-flex-wrap ui-justify-between ui-gap-2">
        <dt className="text-muted">Method:</dt>
        <dd className="font-medium m-0">
          {formatVerificationMethodLabel(audit.method, true)}
        </dd>
      </div>
      <div className="ui-flex ui-flex-wrap ui-justify-between ui-gap-2">
        <dt className="text-muted">Recorded from:</dt>
        <dd className="font-medium m-0">
          {formatAuditSourceLabel(audit.source)}
        </dd>
      </div>
      <div className="ui-flex ui-flex-wrap ui-justify-between ui-gap-2">
        <dt className="text-muted">Time:</dt>
        <dd className="tabular-nums font-medium m-0">
          {formatEventDateTime(audit.verified_at)}
        </dd>
      </div>
      <div className="ui-flex ui-flex-wrap ui-justify-between ui-gap-2">
        <dt className="text-muted">Actor ID:</dt>
        <dd className="tabular-nums text-xs m-0 font-mono">
          {audit.actor_user_id ?? "System (public email link)"}
        </dd>
      </div>
      <div className="ui-flex-col ui-gap-1">
        <dt className="text-muted">Reason:</dt>
        <dd className="m-0 pre-wrap-break">{audit.reason ?? "None"}</dd>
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
  return (
    <div className="grid-2">
      <Card>
        <h2 className="ui-m-0 ui-mb-4 text-lg font-semibold leading-heading text-text-strong">
          Account verification status
        </h2>
        <div className="ui-flex-col ui-gap-3">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 text-sm">
            <span className="text-muted">Status:</span>
            <Badge tone={verified ? "ink" : "neutral"}>
              {verified ? (
                <ShieldCheck size={13} aria-hidden="true" />
              ) : (
                <ShieldAlert size={13} aria-hidden="true" />
              )}
              <span>{verified ? "Verified" : "Not verified"}</span>
            </Badge>
          </div>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 text-sm">
            <span className="text-muted">Method:</span>
            <span className="font-medium">
              {formatVerificationMethodLabel(verificationMethod, verified)}
            </span>
          </div>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 text-sm">
            <span className="text-muted">Verified at:</span>
            <span className="tabular-nums font-medium">
              {verifiedAt ? formatEventDateTime(verifiedAt) : "—"}
            </span>
          </div>

          <hr className="m-0 border-0 border-t border-solid border-border-hairline" />
          <div className="text-xs font-semibold text-subtle uppercase">
            Account verification log
          </div>
          <AuditDetails
            audit={detail.verification_audit}
            emptyFallback={
              verified
                ? "Unknown (legacy data)"
                : "Account has not been verified."
            }
          />

          {canVerifyManually ? (
            <div className="ui-mt-2">
              <Button
                variant="primary"
                size="sm"
                onClick={(e) => onOpenVerifyModal(e.currentTarget)}
              >
                <ShieldCheck size={15} aria-hidden="true" />
                <span>Verify account</span>
              </Button>
            </div>
          ) : null}
        </div>
      </Card>

      <Card>
        <h2 className="ui-m-0 ui-mb-4 text-lg font-semibold leading-heading text-text-strong">
          Email ownership
        </h2>
        <div className="ui-flex-col ui-gap-3">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 text-sm">
            <span className="text-muted">Status:</span>
            <Badge tone={ownershipProven ? "ink" : "outline"}>
              {ownershipProven ? (
                <MailCheck size={13} aria-hidden="true" />
              ) : (
                <MailQuestion size={13} aria-hidden="true" />
              )}
              <span>
                {ownershipProven ? "Verified" : "Not verified"}
              </span>
            </Badge>
          </div>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 text-sm">
            <span className="text-muted">Verified at:</span>
            <span className="tabular-nums font-medium">
              {detail.email_ownership?.verified_at
                ? formatEventDateTime(detail.email_ownership.verified_at)
                : "—"}
            </span>
          </div>

          <Alert tone="info">
            <div>
              Manual account verification only allows sign-in and{" "}
              <strong>does not prove email ownership</strong>.{" "}
              {policySettings ? (
                <>
                  Current configuration:{" "}
                  {policySettings.require_email_ownership_for_password_reset
                    ? "password reset by email currently requires email ownership verification, so manual verification does not unlock this feature; "
                    : "password reset by email currently does not require email ownership verification, so a manually verified account can still reset its password by email; "}
                  {policySettings.require_email_ownership_for_event_emails
                    ? "event notification emails currently require email ownership verification."
                    : "event notification emails currently do not require email ownership verification."}{" "}
                  Adjust in{" "}
                  <Link
                    to="/admin/settings"
                    className="py-1 align-middle font-medium underline underline-offset-4"
                  >
                    Settings
                  </Link>
                  .
                </>
              ) : policyError ? (
                <>
                  Could not load the current global policy ({policyError});
                  unlocking password reset by email and receiving event notification
                  emails depends on the configuration in{" "}
                  <Link
                    to="/admin/settings"
                    className="py-1 align-middle font-medium underline underline-offset-4"
                  >
                    Settings
                  </Link>
                  .
                </>
              ) : (
                <>
                  Unlocking password reset by email and receiving event notification
                  emails depends on the global configuration in{" "}
                  <Link
                    to="/admin/settings"
                    className="py-1 align-middle font-medium underline underline-offset-4"
                  >
                    Settings
                  </Link>
                  .
                </>
              )}
            </div>
          </Alert>

          <hr className="m-0 border-0 border-t border-solid border-border-hairline" />
          <div className="text-xs font-semibold text-subtle uppercase">
            Email ownership log
          </div>
          <AuditDetails
            audit={detail.ownership_audit}
            emptyFallback="No email ownership evidence has been recorded."
          />
        </div>
      </Card>
    </div>
  );
}

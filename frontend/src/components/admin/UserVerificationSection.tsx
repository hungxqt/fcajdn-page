import type { ReactNode } from "react";
import { Link } from "react-router-dom";
import { Card } from "../ui/Card";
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
          {audit.actor_user_id ? (
            <Link to={`/admin/users/${encodeURIComponent(audit.actor_user_id)}`} className="wrap-anywhere underline underline-offset-4">
              {audit.actor_user_id}
            </Link>
          ) : "System (public email link)"}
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
  policySettings,
  policyError,
}: {
  detail: AdminUserDetailView;
  verified: boolean;
  verificationMethod: AccountVerificationMethod | string | null;
  verifiedAt: string | null;
  policySettings: AdminEmailOwnershipSettingsView | null;
  policyError: string | null;
}) {
  return (
    <div className="grid-2">
      <Card compact>
        <details>
          <summary className="min-h-7 cursor-pointer font-semibold text-text-strong outline-none focus-visible:shadow-focus">
            Account verification log
          </summary>
          <div className="ui-flex-col ui-gap-3 pt-2">
            {detail.verification_audit ? (
              <AuditDetails audit={detail.verification_audit} emptyFallback={null} />
            ) : (
              <dl className="ui-m-0 ui-flex-col ui-gap-2 text-sm">
                <div className="ui-flex ui-flex-wrap ui-justify-between ui-gap-2">
                  <dt className="text-muted">Method:</dt>
                  <dd className="m-0 font-medium">
                    {formatVerificationMethodLabel(verificationMethod, verified)}
                  </dd>
                </div>
                <div className="ui-flex ui-flex-wrap ui-justify-between ui-gap-2">
                  <dt className="text-muted">Verified at:</dt>
                  <dd className="m-0 tabular-nums font-medium">
                    {verifiedAt ? formatEventDateTime(verifiedAt) : "—"}
                  </dd>
                </div>
              </dl>
            )}
          </div>
        </details>
      </Card>

      <Card compact>
        <details className="border-x-0 border-b-0 border-t border-solid border-border-hairline pt-2">
          <summary className="min-h-7 cursor-pointer font-semibold text-text-strong outline-none focus-visible:shadow-focus">
            Email ownership log
          </summary>
          <div className="ui-flex-col ui-gap-3 pt-2">
            {!detail.ownership_audit && detail.email_ownership?.verified_at ? (
              <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 text-sm">
                <span className="text-muted">Verified at:</span>
                <span className="tabular-nums font-medium">
                  {formatEventDateTime(detail.email_ownership.verified_at)}
                </span>
              </div>
            ) : null}
            <p className="ui-m-0 text-sm text-text-muted">
              Manual verification allows sign-in only.{" "}
              {policySettings ? (
                <>
                  {policySettings.require_email_ownership_for_password_reset
                    ? "Password reset by email currently requires email ownership verification."
                    : "Password reset by email currently does not require email ownership verification."}{" "}
                  {policySettings.require_email_ownership_for_event_emails
                    ? "Event notification emails currently require email ownership verification."
                    : "Event notification emails currently do not require email ownership verification."}{" "}
                </>
              ) : policyError ? (
                <span title={policyError}>Could not load the email ownership policy. </span>
              ) : null}
              See{" "}
              <Link
                to="/admin/settings"
                className="py-1 align-middle font-medium underline underline-offset-4"
              >
                Settings
              </Link>
              .
            </p>
            <AuditDetails
              audit={detail.ownership_audit}
              emptyFallback="No email ownership evidence has been recorded."
            />
          </div>
        </details>
      </Card>
    </div>
  );
}

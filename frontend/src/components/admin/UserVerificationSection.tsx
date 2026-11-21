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
        <dt className="text-muted">Phương thức:</dt>
        <dd className="font-medium m-0">
          {formatVerificationMethodLabel(audit.method, true)}
        </dd>
      </div>
      <div className="ui-flex ui-flex-wrap ui-justify-between ui-gap-2">
        <dt className="text-muted">Nguồn ghi nhận:</dt>
        <dd className="font-medium m-0">
          {formatAuditSourceLabel(audit.source)}
        </dd>
      </div>
      <div className="ui-flex ui-flex-wrap ui-justify-between ui-gap-2">
        <dt className="text-muted">Thời điểm:</dt>
        <dd className="tabular-nums font-medium m-0">
          {formatEventDateTime(audit.verified_at)}
        </dd>
      </div>
      <div className="ui-flex ui-flex-wrap ui-justify-between ui-gap-2">
        <dt className="text-muted">Mã người thực hiện (actor):</dt>
        <dd className="tabular-nums text-xs m-0 font-mono">
          {audit.actor_user_id ?? "Hệ thống (liên kết email công khai)"}
        </dd>
      </div>
      <div className="ui-flex-col ui-gap-1">
        <dt className="text-muted">Lý do:</dt>
        <dd className="m-0 pre-wrap-break">{audit.reason ?? "Không có"}</dd>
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
          Trạng thái xác minh tài khoản
        </h2>
        <div className="ui-flex-col ui-gap-3">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 text-sm">
            <span className="text-muted">Trạng thái:</span>
            <Badge tone={verified ? "ink" : "neutral"}>
              {verified ? (
                <ShieldCheck size={13} aria-hidden="true" />
              ) : (
                <ShieldAlert size={13} aria-hidden="true" />
              )}
              <span>{verified ? "Đã xác minh" : "Chưa xác minh"}</span>
            </Badge>
          </div>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 text-sm">
            <span className="text-muted">Phương thức:</span>
            <span className="font-medium">
              {formatVerificationMethodLabel(verificationMethod, verified)}
            </span>
          </div>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 text-sm">
            <span className="text-muted">Thời điểm xác minh:</span>
            <span className="tabular-nums font-medium">
              {verifiedAt ? formatEventDateTime(verifiedAt) : "—"}
            </span>
          </div>

          <hr className="m-0 border-0 border-t border-solid border-border-hairline" />
          <div className="text-xs font-semibold text-subtle uppercase">
            Nhật ký xác minh tài khoản
          </div>
          <AuditDetails
            audit={detail.verification_audit}
            emptyFallback={
              verified
                ? "Không rõ (dữ liệu trước revision)"
                : "Tài khoản chưa được xác minh."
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
                <span>Xác minh tài khoản</span>
              </Button>
            </div>
          ) : null}
        </div>
      </Card>

      <Card>
        <h2 className="ui-m-0 ui-mb-4 text-lg font-semibold leading-heading text-text-strong">
          Chứng nhận sở hữu hộp thư (Email Ownership)
        </h2>
        <div className="ui-flex-col ui-gap-3">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 text-sm">
            <span className="text-muted">Trạng thái:</span>
            <Badge tone={ownershipProven ? "ink" : "outline"}>
              {ownershipProven ? (
                <MailCheck size={13} aria-hidden="true" />
              ) : (
                <MailQuestion size={13} aria-hidden="true" />
              )}
              <span>
                {ownershipProven ? "Đã chứng minh" : "Chưa chứng minh"}
              </span>
            </Badge>
          </div>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 text-sm">
            <span className="text-muted">Thời điểm chứng minh:</span>
            <span className="tabular-nums font-medium">
              {detail.email_ownership?.verified_at
                ? formatEventDateTime(detail.email_ownership.verified_at)
                : "—"}
            </span>
          </div>

          <Alert tone="info">
            <div>
              Xác minh tài khoản thủ công chỉ cho phép đăng nhập và{" "}
              <strong>không chứng minh quyền sở hữu hộp thư</strong>.{" "}
              {policySettings ? (
                <>
                  Theo cấu hình hiện tại:{" "}
                  {policySettings.require_email_ownership_for_password_reset
                    ? "đặt lại mật khẩu qua email đang yêu cầu chứng minh hộp thư nên xác minh thủ công không mở khóa tính năng này; "
                    : "đặt lại mật khẩu qua email đang tắt yêu cầu chứng minh hộp thư nên tài khoản đã xác minh thủ công vẫn có thể đặt lại mật khẩu qua email; "}
                  {policySettings.require_email_ownership_for_event_emails
                    ? "email thông báo sự kiện đang yêu cầu chứng minh hộp thư."
                    : "email thông báo sự kiện đang tắt yêu cầu chứng minh hộp thư."}{" "}
                  Điều chỉnh tại{" "}
                  <Link
                    to="/admin/settings"
                    className="py-1 align-middle font-medium underline underline-offset-4"
                  >
                    Cài đặt hệ thống
                  </Link>
                  .
                </>
              ) : policyError ? (
                <>
                  Không tải được chính sách toàn cục hiện tại ({policyError});
                  việc mở khóa đặt lại mật khẩu qua email và nhận email thông
                  báo sự kiện phụ thuộc vào cấu hình tại{" "}
                  <Link
                    to="/admin/settings"
                    className="py-1 align-middle font-medium underline underline-offset-4"
                  >
                    Cài đặt hệ thống
                  </Link>
                  .
                </>
              ) : (
                <>
                  Việc mở khóa đặt lại mật khẩu qua email và nhận email thông
                  báo sự kiện phụ thuộc vào cấu hình toàn cục tại{" "}
                  <Link
                    to="/admin/settings"
                    className="py-1 align-middle font-medium underline underline-offset-4"
                  >
                    Cài đặt hệ thống
                  </Link>
                  .
                </>
              )}
            </div>
          </Alert>

          <hr className="m-0 border-0 border-t border-solid border-border-hairline" />
          <div className="text-xs font-semibold text-subtle uppercase">
            Nhật ký sở hữu hộp thư
          </div>
          <AuditDetails
            audit={detail.ownership_audit}
            emptyFallback="Chưa có bằng chứng sở hữu hộp thư được ghi nhận."
          />
        </div>
      </Card>
    </div>
  );
}

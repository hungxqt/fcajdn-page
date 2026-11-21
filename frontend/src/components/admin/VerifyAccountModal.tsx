import { useEffect, useRef } from "react";
import { Alert } from "../ui/Alert";
import { Button } from "../ui/Button";
import { Card } from "../ui/Card";
import { TextareaField } from "../ui/FormFields";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "../ui/shadcn/dialog";
import {
  VERIFY_ACCOUNT_NOTICE,
  VERIFY_REASON_MAX,
} from "../../lib/accountVerification";
import { countChars } from "../../lib/validation";
import type { AdminUserView } from "../../types/api";

export function VerifyAccountModal({
  open,
  target,
  reason,
  reasonError,
  submitError,
  submitting,
  onReasonChange,
  onClose,
  onConfirm,
}: {
  open: boolean;
  target: AdminUserView | null;
  reason: string;
  reasonError: string | null;
  submitError: string | null;
  submitting: boolean;
  onReasonChange: (value: string) => void;
  onClose: () => void;
  onConfirm: () => void;
}) {
  const panelRef = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    if (!open) return;
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        if (!submitting) {
          event.preventDefault();
          onClose();
        }
        return;
      }
      if (event.key !== "Tab" || !panelRef.current) return;
      const focusable = Array.from(
        panelRef.current.querySelectorAll<HTMLElement>(
          'button:not([disabled]), textarea:not([disabled]), input:not([disabled]), select:not([disabled]), [tabindex]:not([tabindex="-1"])',
        ),
      );
      if (focusable.length === 0) return;
      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [open, submitting, onClose]);
  if (!target) return null;
  const trimmedLength = countChars(reason.trim());
  return (
    <Dialog
      open={open}
      onOpenChange={(nextOpen) => {
        if (!nextOpen && !submitting) onClose();
      }}
    >
      <DialogContent
        ref={panelRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby="verify-account-modal-title"
        aria-describedby="verify-account-modal-desc"
        showCloseButton={false}
        onEscapeKeyDown={(event) => {
          if (submitting) event.preventDefault();
        }}
        onPointerDownOutside={(event) => {
          if (submitting) event.preventDefault();
        }}
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          window.setTimeout(
            () =>
              document
                .querySelector<HTMLTextAreaElement>("#verify-account-reason")
                ?.focus(),
            0,
          );
        }}
      >
        <DialogHeader>
          <div className="ui-flex ui-items-start ui-justify-between ui-gap-3">
            <DialogTitle id="verify-account-modal-title">
              Xác minh tài khoản thủ công
            </DialogTitle>
            <DialogClose asChild>
              <Button
                variant="secondary"
                size="sm"
                disabled={submitting}
                aria-label="Đóng hộp thoại xác minh tài khoản"
              >
                Đóng
              </Button>
            </DialogClose>
          </div>
          <p
            id="verify-account-modal-desc"
            className="ui-m-0 text-sm text-text-muted"
          >
            {VERIFY_ACCOUNT_NOTICE}
          </p>
        </DialogHeader>
        <div className="ui-flex-col ui-gap-4">
          <Card compact>
            <div className="font-semibold text-text-strong">{target.name}</div>
            <div className="break-all text-xs text-text-muted">
              {target.email}
            </div>
          </Card>
          <Alert tone="warning" title="Lưu ý phạm vi xác minh">
            Thao tác này chỉ cập nhật trạng thái xác minh tài khoản.
          </Alert>
          {target.status === "deactivated" ? (
            <Alert tone="info" title="Tài khoản đã tự đóng vĩnh viễn">
              Tài khoản này đã bị chủ sở hữu tự đóng vĩnh viễn và không thể xác
              minh hoặc kích hoạt lại.
            </Alert>
          ) : target.status === "suspended" ? (
            <Alert tone="destructive" title="Tài khoản đang bị tạm khóa">
              Tài khoản này vẫn bị khóa và không thể đăng nhập sau khi xác minh.
              {target.status_reason
                ? ` Lý do khóa hiện tại: ${target.status_reason}`
                : ""}
            </Alert>
          ) : null}
          {submitError ? <Alert tone="destructive">{submitError}</Alert> : null}
          <TextareaField
            id="verify-account-reason"
            label="Lý do xác minh (tùy chọn)"
            rows={3}
            placeholder="Đã đối chiếu thông tin người dùng qua kênh hỗ trợ nội bộ"
            value={reason}
            disabled={submitting}
            error={reasonError ?? undefined}
            hint={`Không bắt buộc · tối đa ${VERIFY_REASON_MAX} ký tự (${trimmedLength}/${VERIFY_REASON_MAX}).`}
            onChange={(e) => onReasonChange(e.target.value)}
          />
        </div>
        <DialogFooter>
          <Button variant="secondary" disabled={submitting} onClick={onClose}>
            Hủy
          </Button>
          <Button
            loading={submitting}
            disabled={submitting}
            onClick={onConfirm}
          >
            Xác nhận xác minh
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

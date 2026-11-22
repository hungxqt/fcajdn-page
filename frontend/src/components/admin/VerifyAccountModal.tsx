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
              Verify account manually
            </DialogTitle>
            <DialogClose asChild>
              <Button
                variant="secondary"
                size="sm"
                disabled={submitting}
                aria-label="Close verify account dialog"
              >
                Close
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
          <Alert tone="warning" title="Verification scope note">
            This action only updates the account verification status.
          </Alert>
          {target.status === "deactivated" ? (
            <Alert tone="info" title="Account was permanently deactivated by its owner">
              This account was permanently deactivated by its owner and cannot be
              verified or reactivated.
            </Alert>
          ) : target.status === "suspended" ? (
            <Alert tone="destructive" title="Account is suspended">
              This account stays suspended and cannot sign in after verification.
              {target.status_reason
                ? ` Current suspension reason: ${target.status_reason}`
                : ""}
            </Alert>
          ) : null}
          {submitError ? <Alert tone="destructive">{submitError}</Alert> : null}
          <TextareaField
            id="verify-account-reason"
            label="Verification reason (optional)"
            rows={3}
            placeholder="Checked the user's details through the internal support channel"
            value={reason}
            disabled={submitting}
            error={reasonError ?? undefined}
            hint={`Optional · up to ${VERIFY_REASON_MAX} characters (${trimmedLength}/${VERIFY_REASON_MAX}).`}
            onChange={(e) => onReasonChange(e.target.value)}
          />
        </div>
        <DialogFooter>
          <Button variant="secondary" disabled={submitting} onClick={onClose}>
            Cancel
          </Button>
          <Button
            loading={submitting}
            disabled={submitting}
            onClick={onConfirm}
          >
            Confirm verification
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

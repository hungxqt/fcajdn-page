import { useCallback, useEffect, useInsertionEffect, useRef, type ReactNode, type RefObject } from 'react';
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  type DialogSize,
} from '@/components/ui/shadcn/dialog';

export type ModalProps = {
  open: boolean;
  title: string;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  size?: DialogSize;
  initialFocusRef?: RefObject<HTMLElement | null>;
  fallbackFocusRef?: RefObject<HTMLElement | null>;
};

export function Modal({
  open,
  title,
  onClose,
  children,
  footer,
  size = 'md',
  initialFocusRef,
  fallbackFocusRef,
}: ModalProps) {
  const openerRef = useRef<HTMLElement | null>(null);

  useInsertionEffect(() => {
    if (open && openerRef.current === null) {
      openerRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    }
  }, [open]);

  const restoreOpenerFocus = useCallback(() => {
    const opener = openerRef.current;
    openerRef.current = null;
    if (!opener) return;
    if (opener.isConnected) {
      opener.focus();
      return;
    }
    const fallback = fallbackFocusRef?.current;
    if (fallback?.isConnected) {
      fallback.focus();
    }
  }, [fallbackFocusRef]);

  useEffect(() => {
    if (!open) return;
    return () => {
      window.setTimeout(restoreOpenerFocus, 0);
    };
  }, [open, restoreOpenerFocus]);

  return (
    <Dialog
      open={open}
      onOpenChange={(nextOpen) => {
        if (!nextOpen) onClose();
      }}
    >
      <DialogContent
        aria-describedby={undefined}
        size={size}
        onOpenAutoFocus={(event) => {
          if (initialFocusRef?.current) {
            event.preventDefault();
            initialFocusRef.current.focus();
          }
        }}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          restoreOpenerFocus();
        }}
      >
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
        </DialogHeader>
        <div className="min-w-0">{children}</div>
        {footer ? <DialogFooter>{footer}</DialogFooter> : null}
      </DialogContent>
    </Dialog>
  );
}

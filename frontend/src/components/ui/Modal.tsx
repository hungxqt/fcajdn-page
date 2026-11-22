import { useCallback, useEffect, useInsertionEffect, useRef, type ReactNode, type RefObject } from 'react';
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/shadcn/dialog';
import { cn } from '@/lib/utils';

export type ModalProps = {
  open: boolean;
  title: string;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  size?: 'md' | 'lg';
  initialFocusRef?: RefObject<HTMLElement | null>;
};

export function Modal({
  open,
  title,
  onClose,
  children,
  footer,
  size = 'md',
  initialFocusRef,
}: ModalProps) {
  const openerRef = useRef<HTMLElement | null>(null);

  useInsertionEffect(() => {
    if (open && openerRef.current === null) {
      openerRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    }
  }, [open]);

  const restoreOpenerFocus = useCallback(() => {
    const opener = openerRef.current;
    if (!opener?.isConnected) return;
    opener.focus();
    openerRef.current = null;
  }, []);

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
        className={cn(size === 'lg' && 'max-w-modal-lg')}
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
        <div>{children}</div>
        {footer ? <DialogFooter>{footer}</DialogFooter> : null}
      </DialogContent>
    </Dialog>
  );
}

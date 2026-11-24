import * as React from 'react';
import { X } from 'lucide-react';
import { cn } from '@/lib/utils';
import {
  NativeModalClose,
  NativeModalContent,
  NativeModalDescription,
  NativeModalRoot,
  NativeModalTitle,
  NativeModalTrigger,
  type NativeModalContentProps,
} from './native-modal-dialog';

const panelClass =
  'fixed inset-0 z-50 m-auto box-border grid w-11/12 max-w-modal ui-gap-4 ui-dialog-max-height overflow-y-auto overscroll-contain rounded-md border border-solid border-border-hairline bg-surface-base p-6 font-sans ui-text-sm text-text-default shadow-overlay outline-hidden motion-reduce:transition-none';

function Dialog(props: React.ComponentProps<typeof NativeModalRoot>) {
  return <NativeModalRoot data-slot="dialog" {...props} />;
}

function DialogTrigger(props: React.ComponentProps<typeof NativeModalTrigger>) {
  return <NativeModalTrigger data-slot="dialog-trigger" {...props} />;
}

function DialogPortal({ children }: { children?: React.ReactNode }) {
  return <>{children}</>;
}

function DialogClose(props: React.ComponentProps<typeof NativeModalClose>) {
  return <NativeModalClose data-slot="dialog-close" {...props} />;
}

function DialogOverlay(props: React.HTMLAttributes<HTMLDivElement>) {
  void props;
  return null;
}

function DialogContent({
  className,
  children,
  showCloseButton = true,
  ...props
}: NativeModalContentProps & { showCloseButton?: boolean }) {
  return (
    <NativeModalContent
      className={cn(panelClass, className)}
      data-slot="dialog-content"
      {...props}
    >
      {children}
      {showCloseButton ? (
        <DialogClose
          aria-label="Close dialog"
          className="absolute right-4 top-4 ui-m-0 inline-flex h-8 w-8 box-border ui-items-center justify-center rounded-lg border-0 border-solid bg-transparent p-0 font-inherit text-text-muted transition-colors duration-instant hover:bg-surface-muted hover:text-text-strong focus-visible:outline-hidden focus-visible:shadow-focus active:bg-surface-hover disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none"
        >
          <X aria-hidden="true" className="size-5" />
        </DialogClose>
      ) : null}
    </NativeModalContent>
  );
}

function DialogHeader({ className, ...props }: React.ComponentProps<'div'>) {
  return (
    <div
      className={cn('ui-flex ui-flex-col ui-gap-2 pr-8', className)}
      data-slot="dialog-header"
      {...props}
    />
  );
}

function DialogFooter({ className, ...props }: React.ComponentProps<'div'>) {
  return (
    <div
      className={cn('ui-flex ui-flex-wrap ui-items-center ui-justify-end ui-gap-2 pt-2', className)}
      data-slot="dialog-footer"
      {...props}
    />
  );
}

function DialogTitle({ className, ...props }: React.ComponentProps<typeof NativeModalTitle>) {
  return (
    <NativeModalTitle
      className={cn('ui-m-0 text-lg ui-font-semibold text-text-strong text-balance', className)}
      data-slot="dialog-title"
      {...props}
    />
  );
}

function DialogDescription({
  className,
  ...props
}: React.ComponentProps<typeof NativeModalDescription>) {
  return (
    <NativeModalDescription
      className={cn('ui-m-0 ui-text-sm text-text-muted text-pretty', className)}
      data-slot="dialog-description"
      {...props}
    />
  );
}

export {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogOverlay,
  DialogPortal,
  DialogTitle,
  DialogTrigger,
};

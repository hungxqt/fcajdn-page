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

export type DialogSize = 'sm' | 'md' | 'lg' | 'xl' | 'full';

const dialogSizeClasses: Record<DialogSize, string> = {
  sm: 'max-w-modal-sm',
  md: 'max-w-modal',
  lg: 'max-w-modal-lg',
  xl: 'max-w-modal-xl',
  full: 'max-w-none min-h-[calc(100dvh-2*var(--layout-gutter))]',
};

const panelClass =
  'fixed inset-0 z-50 m-auto box-border grid grid-cols-[minmax(0,1fr)] content-start w-[calc(100%-2*var(--spacing-ext-16))] max-w-modal ui-gap-4 ui-dialog-max-height overflow-y-auto overscroll-contain rounded-md border border-solid border-border-hairline bg-surface-base p-ext-16 font-sans ui-text-sm text-text-default shadow-overlay outline-hidden motion-reduce:transition-none sm:p-7';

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
  size = 'md',
  ...props
}: NativeModalContentProps & { showCloseButton?: boolean; size?: DialogSize }) {
  return (
    <NativeModalContent
      className={cn(panelClass, dialogSizeClasses[size], className)}
      data-slot="dialog-content"
      data-size={size}
      {...props}
    >
      {children}
      {showCloseButton ? (
        <DialogClose
          aria-label="Close dialog"
          className="absolute right-4 top-4 ui-m-0 ui-inline-flex h-control-md w-control-md box-border ui-items-center ui-justify-center rounded-lg border-0 border-solid bg-transparent p-0 font-inherit text-text-muted transition-colors duration-instant hover:bg-surface-muted hover:text-text-strong focus-visible:outline-hidden focus-visible:shadow-focus active:bg-surface-hover disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none sm:right-6 sm:top-6"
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
      className={cn('ui-flex min-w-0 ui-flex-col ui-gap-2 pr-ext-48', className)}
      data-slot="dialog-header"
      {...props}
    />
  );
}

function DialogFooter({ className, ...props }: React.ComponentProps<'div'>) {
  return (
    <div
      className={cn(
        'ui-dialog-footer mt-1 border-0 border-t border-solid border-border-hairline pt-4',
        className,
      )}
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

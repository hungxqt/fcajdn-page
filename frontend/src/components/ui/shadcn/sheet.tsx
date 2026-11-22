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

function Sheet(props: React.ComponentProps<typeof NativeModalRoot>) {
  return <NativeModalRoot data-slot="sheet" {...props} />;
}

function SheetTrigger(props: React.ComponentProps<typeof NativeModalTrigger>) {
  return <NativeModalTrigger data-slot="sheet-trigger" {...props} />;
}

function SheetClose(props: React.ComponentProps<typeof NativeModalClose>) {
  return <NativeModalClose data-slot="sheet-close" {...props} />;
}

function SheetPortal({ children }: { children?: React.ReactNode }) {
  return <>{children}</>;
}

function SheetOverlay(props: React.HTMLAttributes<HTMLDivElement>) {
  void props;
  return null;
}

const SIDE_CLASSES = {
  right: 'inset-y-0 right-0 left-auto h-dvh w-3/4 max-w-sm',
  left: 'inset-y-0 left-0 right-auto h-dvh w-3/4 max-w-sm',
  top: 'inset-x-0 top-0 bottom-auto w-full',
  bottom: 'inset-x-0 bottom-0 top-auto w-full',
} as const;

function SheetContent({
  className,
  children,
  side = 'right',
  ...props
}: NativeModalContentProps & { side?: 'top' | 'right' | 'bottom' | 'left' }) {
  return (
    <NativeModalContent
      className={cn(
        'fixed z-50 m-0 ui-flex max-h-screen box-border ui-flex-col ui-gap-4 overflow-y-auto border border-solid border-border-hairline bg-surface-base p-6 font-sans ui-text-sm text-text-default shadow-overlay outline-hidden motion-reduce:transition-none',
        SIDE_CLASSES[side],
        className,
      )}
      data-side={side}
      data-slot="sheet-content"
      {...props}
    >
      {children}
      <SheetClose
        aria-label="Close panel"
        className="absolute right-4 top-4 ui-m-0 inline-flex h-8 w-8 box-border ui-items-center justify-center rounded-lg border-0 border-solid bg-transparent p-0 font-inherit text-text-muted transition-colors duration-instant hover:bg-surface-muted focus-visible:outline-hidden focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none"
      >
        <X aria-hidden="true" className="size-5" />
      </SheetClose>
    </NativeModalContent>
  );
}

function SheetHeader({ className, ...props }: React.ComponentProps<'div'>) {
  return <div className={cn('ui-flex ui-flex-col ui-gap-2 pr-8', className)} data-slot="sheet-header" {...props} />;
}

function SheetFooter({ className, ...props }: React.ComponentProps<'div'>) {
  return <div className={cn('mt-auto ui-flex ui-flex-col ui-gap-2', className)} data-slot="sheet-footer" {...props} />;
}

function SheetTitle({ className, ...props }: React.ComponentProps<typeof NativeModalTitle>) {
  return (
    <NativeModalTitle
      className={cn('ui-m-0 text-lg ui-font-semibold text-text-strong text-balance', className)}
      data-slot="sheet-title"
      {...props}
    />
  );
}

function SheetDescription({
  className,
  ...props
}: React.ComponentProps<typeof NativeModalDescription>) {
  return (
    <NativeModalDescription
      className={cn('ui-m-0 ui-text-sm text-text-muted text-pretty', className)}
      data-slot="sheet-description"
      {...props}
    />
  );
}

export {
  Sheet,
  SheetTrigger,
  SheetClose,
  SheetContent,
  SheetHeader,
  SheetFooter,
  SheetTitle,
  SheetDescription,
  SheetOverlay,
  SheetPortal,
};

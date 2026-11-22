import * as React from 'react';
import { cn } from '@/lib/utils';
import {
  NativeModalClose,
  NativeModalContent,
  NativeModalDescription,
  NativeModalRoot,
  NativeModalTitle,
  NativeModalTrigger,
  type NativeModalContentProps,
  type NativeModalRootProps,
} from './native-modal-dialog';

function Drawer({
  modal,
  ...props
}: NativeModalRootProps & { modal?: boolean }) {
  void modal;
  return <NativeModalRoot data-slot="drawer" {...props} />;
}

function DrawerTrigger(props: React.ComponentProps<typeof NativeModalTrigger>) {
  return <NativeModalTrigger data-slot="drawer-trigger" {...props} />;
}

function DrawerPortal({ children }: { children?: React.ReactNode }) {
  return <>{children}</>;
}

function DrawerClose(props: React.ComponentProps<typeof NativeModalClose>) {
  return <NativeModalClose data-slot="drawer-close" {...props} />;
}

function DrawerOverlay(props: React.HTMLAttributes<HTMLDivElement>) {
  void props;
  return null;
}

function DrawerContent({ className, children, ...props }: NativeModalContentProps) {
  return (
    <NativeModalContent
      className={cn(
        'fixed inset-x-0 bottom-0 top-auto z-50 m-0 ui-flex max-h-screen w-full box-border ui-flex-col overflow-y-auto rounded-t-md border border-solid border-border-hairline bg-surface-base p-6 font-sans ui-text-sm text-text-default shadow-overlay outline-hidden',
        className,
      )}
      data-slot="drawer-content"
      {...props}
    >
      <div className="ui-flex ui-flex-col">
        <div
          aria-hidden="true"
          className="mx-auto ui-mb-4 h-1 w-8 shrink-0 rounded-lg bg-border-default"
        />
        {children}
      </div>
    </NativeModalContent>
  );
}

function DrawerHeader({ className, ...props }: React.ComponentProps<'div'>) {
  return <div className={cn('ui-flex ui-flex-col ui-gap-2', className)} data-slot="drawer-header" {...props} />;
}

function DrawerFooter({ className, ...props }: React.ComponentProps<'div'>) {
  return <div className={cn('mt-auto ui-flex ui-flex-col ui-gap-2 pt-4', className)} data-slot="drawer-footer" {...props} />;
}

function DrawerTitle({ className, ...props }: React.ComponentProps<typeof NativeModalTitle>) {
  return (
    <NativeModalTitle
      className={cn('ui-m-0 text-lg ui-font-semibold text-text-strong text-balance', className)}
      data-slot="drawer-title"
      {...props}
    />
  );
}

function DrawerDescription({
  className,
  ...props
}: React.ComponentProps<typeof NativeModalDescription>) {
  return (
    <NativeModalDescription
      className={cn('ui-m-0 ui-text-sm text-text-muted text-pretty', className)}
      data-slot="drawer-description"
      {...props}
    />
  );
}

export {
  Drawer,
  DrawerPortal,
  DrawerOverlay,
  DrawerTrigger,
  DrawerClose,
  DrawerContent,
  DrawerHeader,
  DrawerFooter,
  DrawerTitle,
  DrawerDescription,
};

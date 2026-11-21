import * as React from 'react';
import { X } from 'lucide-react';
import { Dialog as SheetPrimitive } from 'radix-ui';
import { cn } from '@/lib/utils';

function Sheet(props: React.ComponentProps<typeof SheetPrimitive.Root>) {
  return <SheetPrimitive.Root data-slot="sheet" {...props} />;
}
function SheetTrigger(props: React.ComponentProps<typeof SheetPrimitive.Trigger>) {
  return <SheetPrimitive.Trigger data-slot="sheet-trigger" {...props} />;
}
function SheetClose(props: React.ComponentProps<typeof SheetPrimitive.Close>) {
  return <SheetPrimitive.Close data-slot="sheet-close" {...props} />;
}
function SheetPortal(props: React.ComponentProps<typeof SheetPrimitive.Portal>) {
  return <SheetPrimitive.Portal data-slot="sheet-portal" {...props} />;
}
function SheetOverlay({ className, ...props }: React.ComponentProps<typeof SheetPrimitive.Overlay>) {
  return <SheetPrimitive.Overlay className={cn('glass-scrim fixed inset-0 z-50', className)} data-slot="sheet-overlay" {...props} />;
}
function SheetContent({ className, children, side = 'right', ...props }: React.ComponentProps<typeof SheetPrimitive.Content> & { side?: 'top' | 'right' | 'bottom' | 'left' }) {
  return (
    <SheetPortal>
      <SheetOverlay />
      <SheetPrimitive.Content
        className={cn('fixed z-50 ui-flex max-h-screen box-border ui-flex-col ui-gap-4 overflow-y-auto border border-solid border-border-hairline bg-surface-base p-6 font-sans ui-text-sm text-text-default shadow-overlay outline-hidden transition-transform duration-instant ease-out motion-reduce:transition-none data-[state=open]:translate-x-0 data-[state=open]:translate-y-0 data-[side=right]:inset-y-0 data-[side=right]:right-0 data-[side=right]:w-3/4 data-[side=right]:max-w-sm data-[side=right]:translate-x-full data-[side=left]:inset-y-0 data-[side=left]:left-0 data-[side=left]:w-3/4 data-[side=left]:max-w-sm data-[side=left]:-translate-x-full data-[side=top]:inset-x-0 data-[side=top]:top-0 data-[side=top]:-translate-y-full data-[side=bottom]:inset-x-0 data-[side=bottom]:bottom-0 data-[side=bottom]:translate-y-full', className)}
        data-side={side}
        data-slot="sheet-content"
        {...props}
      >
        {children}
        <SheetPrimitive.Close aria-label="Close panel" className="absolute right-4 top-4 ui-m-0 inline-flex h-8 w-8 box-border ui-items-center justify-center rounded-lg border-0 border-solid bg-transparent p-0 font-inherit text-text-muted transition-colors duration-instant hover:bg-surface-muted focus-visible:outline-hidden focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none">
          <X aria-hidden="true" className="size-5" />
        </SheetPrimitive.Close>
      </SheetPrimitive.Content>
    </SheetPortal>
  );
}
function SheetHeader({ className, ...props }: React.ComponentProps<'div'>) { return <div className={cn('ui-flex ui-flex-col ui-gap-2 pr-8', className)} data-slot="sheet-header" {...props} />; }
function SheetFooter({ className, ...props }: React.ComponentProps<'div'>) { return <div className={cn('mt-auto ui-flex ui-flex-col ui-gap-2', className)} data-slot="sheet-footer" {...props} />; }
function SheetTitle({ className, ...props }: React.ComponentProps<typeof SheetPrimitive.Title>) { return <SheetPrimitive.Title className={cn('ui-m-0 text-lg ui-font-semibold text-text-strong text-balance', className)} data-slot="sheet-title" {...props} />; }
function SheetDescription({ className, ...props }: React.ComponentProps<typeof SheetPrimitive.Description>) { return <SheetPrimitive.Description className={cn('ui-m-0 ui-text-sm text-text-muted text-pretty', className)} data-slot="sheet-description" {...props} />; }

export { Sheet, SheetTrigger, SheetClose, SheetContent, SheetHeader, SheetFooter, SheetTitle, SheetDescription };

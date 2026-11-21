import * as React from 'react';
import { FocusScope } from '@radix-ui/react-focus-scope';
import { Drawer as DrawerPrimitive } from 'vaul';
import { cn } from '@/lib/utils';

function Drawer({ modal = true, ...props }: React.ComponentProps<typeof DrawerPrimitive.Root>) {
  return <DrawerPrimitive.Root modal={modal} data-slot="drawer" {...props} />;
}
function DrawerTrigger(props: React.ComponentProps<typeof DrawerPrimitive.Trigger>) { return <DrawerPrimitive.Trigger data-slot="drawer-trigger" {...props} />; }
function DrawerPortal(props: React.ComponentProps<typeof DrawerPrimitive.Portal>) { return <DrawerPrimitive.Portal data-slot="drawer-portal" {...props} />; }
function DrawerClose(props: React.ComponentProps<typeof DrawerPrimitive.Close>) { return <DrawerPrimitive.Close data-slot="drawer-close" {...props} />; }
function DrawerOverlay({ className, ...props }: React.ComponentProps<typeof DrawerPrimitive.Overlay>) { return <DrawerPrimitive.Overlay className={cn('glass-scrim fixed inset-0 z-50', className)} data-slot="drawer-overlay" {...props} />; }
function DrawerContent({ className, children, ...props }: React.ComponentProps<typeof DrawerPrimitive.Content>) {
  return (
    <DrawerPortal>
      <DrawerOverlay />
      <DrawerPrimitive.Content
        aria-modal="true"
        className={cn('fixed inset-x-0 bottom-0 z-50 ui-flex max-h-screen box-border ui-flex-col overflow-y-auto rounded-t-md border border-solid border-border-hairline bg-surface-base p-6 font-sans ui-text-sm text-text-default shadow-overlay outline-hidden', className)}
        data-slot="drawer-content"
        {...props}
      >
        <FocusScope loop trapped>
          <div className="ui-flex ui-flex-col">
            <div aria-hidden="true" className="mx-auto ui-mb-4 h-1 w-8 shrink-0 rounded-lg bg-border-default" />
            {children}
          </div>
        </FocusScope>
      </DrawerPrimitive.Content>
    </DrawerPortal>
  );
}
function DrawerHeader({ className, ...props }: React.ComponentProps<'div'>) { return <div className={cn('ui-flex ui-flex-col ui-gap-2', className)} data-slot="drawer-header" {...props} />; }
function DrawerFooter({ className, ...props }: React.ComponentProps<'div'>) { return <div className={cn('mt-auto ui-flex ui-flex-col ui-gap-2 pt-4', className)} data-slot="drawer-footer" {...props} />; }
function DrawerTitle({ className, ...props }: React.ComponentProps<typeof DrawerPrimitive.Title>) { return <DrawerPrimitive.Title className={cn('ui-m-0 text-lg ui-font-semibold text-text-strong text-balance', className)} data-slot="drawer-title" {...props} />; }
function DrawerDescription({ className, ...props }: React.ComponentProps<typeof DrawerPrimitive.Description>) { return <DrawerPrimitive.Description className={cn('ui-m-0 ui-text-sm text-text-muted text-pretty', className)} data-slot="drawer-description" {...props} />; }

export { Drawer, DrawerPortal, DrawerOverlay, DrawerTrigger, DrawerClose, DrawerContent, DrawerHeader, DrawerFooter, DrawerTitle, DrawerDescription };

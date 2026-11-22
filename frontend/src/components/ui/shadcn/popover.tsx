import * as React from 'react';
import { Popover as PopoverPrimitive } from 'radix-ui';
import { cn } from '@/lib/utils';

function Popover(props: React.ComponentProps<typeof PopoverPrimitive.Root>) { return <PopoverPrimitive.Root data-slot="popover" {...props} />; }
function PopoverTrigger(props: React.ComponentProps<typeof PopoverPrimitive.Trigger>) { return <PopoverPrimitive.Trigger data-slot="popover-trigger" {...props} />; }
function PopoverAnchor(props: React.ComponentProps<typeof PopoverPrimitive.Anchor>) { return <PopoverPrimitive.Anchor data-slot="popover-anchor" {...props} />; }
function PopoverContent({ className, align = 'center', sideOffset = 6, ...props }: React.ComponentProps<typeof PopoverPrimitive.Content>) {
  return (
    <PopoverPrimitive.Portal>
      <PopoverPrimitive.Content align={align} sideOffset={sideOffset} className={cn('glass-strong z-50 ui-flex w-72 origin-(--radix-popover-content-transform-origin) box-border ui-flex-col ui-gap-3 rounded-md border border-solid border-glass-border p-4 font-sans ui-text-sm text-text-default shadow-overlay outline-hidden data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=closed]:zoom-out-95 motion-reduce:animate-none motion-reduce:transition-none', className)} data-slot="popover-content" {...props} />
    </PopoverPrimitive.Portal>
  );
}
function PopoverHeader({ className, ...props }: React.ComponentProps<'div'>) { return <div className={cn('ui-flex ui-flex-col ui-gap-1', className)} data-slot="popover-header" {...props} />; }
function PopoverTitle({ className, ...props }: React.ComponentProps<'h2'>) { return <h2 className={cn('ui-m-0 ui-text-sm ui-font-semibold text-text-strong text-balance', className)} data-slot="popover-title" {...props} />; }
function PopoverDescription({ className, ...props }: React.ComponentProps<'p'>) { return <p className={cn('ui-m-0 ui-text-sm text-text-muted text-pretty', className)} data-slot="popover-description" {...props} />; }

export { Popover, PopoverAnchor, PopoverContent, PopoverDescription, PopoverHeader, PopoverTitle, PopoverTrigger };

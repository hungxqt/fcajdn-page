import * as React from 'react';
import { Tabs as TabsPrimitive } from 'radix-ui';
import { cn } from '@/lib/utils';

function Tabs({ className, ...props }: React.ComponentProps<typeof TabsPrimitive.Root>) { return <TabsPrimitive.Root className={cn('ui-flex ui-flex-col ui-gap-4', className)} data-slot="tabs" {...props} />; }
function TabsList({ className, ...props }: React.ComponentProps<typeof TabsPrimitive.List>) { return <TabsPrimitive.List className={cn('inline-flex w-fit box-border ui-items-center ui-gap-1 rounded-lg bg-surface-muted p-1', className)} data-slot="tabs-list" {...props} />; }
function TabsTrigger({ className, ...props }: React.ComponentProps<typeof TabsPrimitive.Trigger>) { return <TabsPrimitive.Trigger className={cn('ui-m-0 inline-flex min-h-8 box-border ui-flex-1 ui-items-center justify-center rounded-lg border-0 border-solid bg-transparent px-4 py-2 font-inherit ui-text-sm ui-font-medium text-text-muted transition-colors duration-instant hover:bg-surface-hover hover:text-text-strong focus-visible:outline-hidden focus-visible:shadow-focus active:bg-surface-hover data-[state=active]:bg-surface-base data-[state=active]:text-text-strong disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none', className)} data-slot="tabs-trigger" {...props} />; }
function TabsContent({ className, ...props }: React.ComponentProps<typeof TabsPrimitive.Content>) { return <TabsPrimitive.Content className={cn('outline-hidden focus-visible:shadow-focus', className)} data-slot="tabs-content" {...props} />; }
export { Tabs, TabsList, TabsTrigger, TabsContent };

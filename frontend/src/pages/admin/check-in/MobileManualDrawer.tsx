import type { ReactNode, RefObject } from 'react';
import {
  Drawer,
  DrawerContent,
  DrawerDescription,
  DrawerHeader,
  DrawerTitle,
} from '../../../components/ui/shadcn/drawer';
import { ManualEntryForm } from './ManualEntryForm';
import type { AdminCheckInModel } from './useAdminCheckIn';

export default function MobileManualDrawer({ model, triggerRef, children }: { model: AdminCheckInModel; triggerRef: RefObject<HTMLButtonElement | null>; children: ReactNode }) {
  const handleOpenChange = (open: boolean) => {
    model.setManualOpen(open);
    if (!open) window.setTimeout(() => triggerRef.current?.focus(), 0);
  };
  return (
    <Drawer open={model.manualOpen} onOpenChange={handleOpenChange}>
      <DrawerContent>
        <DrawerHeader>
          <DrawerTitle>Manual check-in</DrawerTitle>
          <DrawerDescription>Enter a ticket code or find the guest by name or email.</DrawerDescription>
        </DrawerHeader>
        <div className="ui-mt-4 ui-flex ui-flex-col ui-gap-4">
          <ManualEntryForm model={model} autoFocus />
          {children}
        </div>
      </DrawerContent>
    </Drawer>
  );
}

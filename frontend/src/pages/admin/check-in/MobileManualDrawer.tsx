import type { RefObject } from 'react';
import {
  Drawer,
  DrawerContent,
  DrawerDescription,
  DrawerHeader,
  DrawerTitle,
} from '../../../components/ui/shadcn/drawer';
import { ManualEntryForm } from './ManualEntryForm';
import type { AdminCheckInModel } from './useAdminCheckIn';

export default function MobileManualDrawer({ model, triggerRef }: { model: AdminCheckInModel; triggerRef: RefObject<HTMLButtonElement | null> }) {
  const handleOpenChange = (open: boolean) => {
    model.setManualOpen(open);
    if (!open) window.setTimeout(() => triggerRef.current?.focus(), 0);
  };
  return (
    <Drawer open={model.manualOpen} onOpenChange={handleOpenChange}>
      <DrawerContent>
        <DrawerHeader>
          <DrawerTitle>Nhập mã vé thủ công</DrawerTitle>
          <DrawerDescription>Dùng khi camera không khả dụng hoặc mã QR bị hỏng.</DrawerDescription>
        </DrawerHeader>
        <div className="ui-mt-4"><ManualEntryForm model={model} autoFocus /></div>
      </DrawerContent>
    </Drawer>
  );
}

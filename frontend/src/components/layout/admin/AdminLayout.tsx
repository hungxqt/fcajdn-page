import { useState, type ReactNode } from 'react';
import { Menu } from 'lucide-react';
import { useLocation } from 'react-router-dom';
import { Button } from '@/components/ui/Button';
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
  SheetTrigger,
} from '@/components/ui/shadcn/sheet';
import { AdminSidebar } from './AdminSidebar';
import { EventSubNav } from './EventSubNav';
import { getEventIdFromLocation } from './adminNav';

export default function AdminLayout({ children }: { children: ReactNode }) {
  const { pathname, search } = useLocation();
  const eventId = getEventIdFromLocation(pathname, search);
  const [drawerOpen, setDrawerOpen] = useState(false);

  return (
    <div className="mx-auto w-full max-w-layout-container-max lg:flex!">
      <aside aria-label="Điều hướng quản trị" className="hidden w-(--layout-sidebar-width) shrink-0 border-r border-border-hairline bg-surface-base px-4 py-6 lg:block!">
        <div className="sticky top-(--layout-header-height)">
          <AdminSidebar labelled={false} />
        </div>
      </aside>

      <div className="min-w-0 flex-1">
        <div className="border-b border-border-hairline bg-surface-base px-ext-16 py-3 lg:hidden!">
          <Sheet open={drawerOpen} onOpenChange={setDrawerOpen}>
            <SheetTrigger asChild>
              <Button variant="outline" size="md" className="py-4!" aria-label="Mở điều hướng quản trị">
                <Menu aria-hidden="true" className="size-ext-16" />
                Mở điều hướng quản trị
              </Button>
            </SheetTrigger>
            <SheetContent side="left" className="w-(--layout-sidebar-width) px-4 py-6">
              <SheetHeader>
                <SheetTitle>Quản trị</SheetTitle>
                <SheetDescription>Chọn khu vực cần quản lý.</SheetDescription>
              </SheetHeader>
              <AdminSidebar onNavigate={() => setDrawerOpen(false)} />
            </SheetContent>
          </Sheet>
        </div>

        {eventId ? <EventSubNav key={eventId} eventId={eventId} /> : null}
        <div className="min-w-0 px-ext-16 py-6 md:px-7 lg:px-ext-32">{children}</div>
      </div>
    </div>
  );
}

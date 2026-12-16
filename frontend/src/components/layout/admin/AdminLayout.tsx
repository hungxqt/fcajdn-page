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
    <div className="mx-auto w-full max-w-layout-container-max lg:flex">
      <aside aria-label="Admin navigation" className="hidden w-(--layout-sidebar-width) shrink-0 border-r border-border-hairline bg-surface-base px-4 py-6 lg:block">
        <div className="sticky top-(--layout-header-height)">
          <AdminSidebar labelled={false} />
        </div>
      </aside>

      <div className="min-w-0 flex-1">
        <div className="border-b border-border-hairline bg-surface-base px-ext-16 py-3 lg:hidden">
          <Sheet open={drawerOpen} onOpenChange={setDrawerOpen}>
            <SheetTrigger asChild>
              <Button variant="outline" size="lg">
                <Menu aria-hidden="true" className="size-ext-16" />
                Admin menu
              </Button>
            </SheetTrigger>
            <SheetContent side="left" className="w-(--layout-sidebar-width) overflow-hidden px-4 py-6">
              <SheetHeader className="shrink-0">
                <SheetTitle>Admin menu</SheetTitle>
                <SheetDescription>Choose an area to manage.</SheetDescription>
              </SheetHeader>
              <div className="min-h-0 overflow-y-auto p-1">
                <AdminSidebar onNavigate={() => setDrawerOpen(false)} />
              </div>
            </SheetContent>
          </Sheet>
        </div>

        {eventId ? <EventSubNav key={eventId} eventId={eventId} /> : null}
        <div className="min-w-0 px-ext-16 py-6 md:px-7 lg:px-ext-32">{children}</div>
      </div>
    </div>
  );
}

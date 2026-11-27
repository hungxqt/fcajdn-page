import { lazy, Suspense, useEffect, useRef, useState, type ReactNode } from 'react';
import { Keyboard } from 'lucide-react';
import { Button } from '../../../components/ui/Button';
import { ManualEntryForm } from './ManualEntryForm';
import type { AdminCheckInModel } from './useAdminCheckIn';

const MobileManualDrawer = lazy(() => import('./MobileManualDrawer'));

export function ManualEntryPanel({ model, children }: { model: AdminCheckInModel; children: ReactNode }) {
  const [desktop, setDesktop] = useState(() => typeof window !== 'undefined' && window.innerWidth >= 768);
  const mobileTriggerRef = useRef<HTMLButtonElement | null>(null);
  useEffect(() => {
    if (typeof window.matchMedia !== 'function') return undefined;
    const media = window.matchMedia('(min-width: 768px)');
    const update = () => setDesktop(media.matches);
    update();
    media.addEventListener?.('change', update);
    return () => media.removeEventListener?.('change', update);
  }, []);

  if (desktop) {
    return (
      <aside className="ui-flex ui-flex-col ui-gap-4 rounded-md border border-solid border-border-hairline bg-surface-base p-6 shadow-card" aria-labelledby="manual-entry-heading">
        <div>
          <h2 id="manual-entry-heading" className="ui-m-0 text-lg ui-font-semibold text-text-strong">Manual entry</h2>
          <p className="ui-m-0 ui-mt-2 ui-text-sm text-text-muted">Use when the camera is unavailable or the QR code is damaged.</p>
        </div>
        <ManualEntryForm model={model} />
        {children}
      </aside>
    );
  }

  return (
    <>
      <Button ref={mobileTriggerRef} variant="outline" size="lg" className="w-full" onClick={() => model.setManualOpen(true)}>
        <Keyboard className="size-ext-16" aria-hidden="true" /> Enter ticket code or find guest
      </Button>
      {model.manualOpen ? (
        <Suspense fallback={<span className="sr-only" role="status">Opening manual check-in</span>}>
          <MobileManualDrawer model={model} triggerRef={mobileTriggerRef}>{children}</MobileManualDrawer>
        </Suspense>
      ) : null}
    </>
  );
}

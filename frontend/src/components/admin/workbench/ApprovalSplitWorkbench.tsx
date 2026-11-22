import { Keyboard, X } from 'lucide-react';
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { Button } from '@/components/ui/Button';
import { Modal } from '@/components/ui/Modal';
import { Drawer, DrawerClose, DrawerContent, DrawerDescription, DrawerHeader, DrawerTitle } from '@/components/ui/shadcn/drawer';

const STORAGE_KEY = 'fcaj:admin-shortcuts-enabled';

function isTypingTarget(target: EventTarget | null) {
  return target instanceof HTMLElement && (target.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName));
}

export interface WorkbenchShortcuts {
  approve?: () => void;
  waitlist?: () => void;
  reject?: () => void;
  next?: () => void;
  previous?: () => void;
}

export function ApprovalSplitWorkbench({ list, inspector, hasSelection, inspectorOpen, onInspectorOpenChange, shortcuts, announcement }: { list: ReactNode; inspector: ReactNode; hasSelection: boolean; inspectorOpen: boolean; onInspectorOpenChange: (open: boolean) => void; shortcuts: WorkbenchShortcuts; announcement?: string }) {
  const closeButtonRef = useRef<HTMLButtonElement>(null);
  const drawerOpenerRef = useRef<HTMLElement | null>(null);
  const drawerWasOpenRef = useRef(false);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const [enabled, setEnabled] = useState(() => typeof window === 'undefined' || window.localStorage.getItem(STORAGE_KEY) !== 'false');

  useEffect(() => {
    const handleKey = (event: KeyboardEvent) => {
      if (!enabled || !hasSelection || isTypingTarget(event.target) || (event.target instanceof HTMLElement && event.target.closest('[role="dialog"], dialog')) || event.altKey || event.ctrlKey || event.metaKey) return;
      const action = ({ a: shortcuts.approve, w: shortcuts.waitlist, r: shortcuts.reject, j: shortcuts.next, k: shortcuts.previous } as const)[event.key.toLowerCase() as 'a'];
      if (action) { event.preventDefault(); action(); }
    };
    document.addEventListener('keydown', handleKey);
    return () => document.removeEventListener('keydown', handleKey);
  }, [enabled, hasSelection, shortcuts]);

  useEffect(() => {
    if (inspectorOpen) {
      const active = document.activeElement;
      if (active instanceof HTMLElement && active !== document.body && !active.closest('[role="dialog"], dialog')) drawerOpenerRef.current = active;
      drawerWasOpenRef.current = true;
      const frame = window.requestAnimationFrame(() => closeButtonRef.current?.focus());
      return () => window.cancelAnimationFrame(frame);
    }
    if (drawerWasOpenRef.current) {
      drawerWasOpenRef.current = false;
      const timer = window.setTimeout(() => drawerOpenerRef.current?.focus(), 50);
      return () => window.clearTimeout(timer);
    }
  }, [inspectorOpen]);

  const toggleEnabled = () => {
    const next = !enabled;
    setEnabled(next);
    window.localStorage.setItem(STORAGE_KEY, String(next));
  };

  return (
    <div
      className="ui-flex ui-flex-col ui-gap-4"
      data-slot="approval-workbench"
      onFocusCapture={(event) => { if (!inspectorOpen && event.target instanceof HTMLElement) drawerOpenerRef.current = event.target; }}
      onClickCapture={(event) => { if (!inspectorOpen && event.target instanceof HTMLElement) drawerOpenerRef.current = event.target.closest('button, tr, a') as HTMLElement | null; }}
    >
      <div className="ui-flex ui-justify-end"><Button className="ui-touch-target" size="sm" variant="outline" onClick={() => setShortcutsOpen(true)}><Keyboard className="size-ext-16" aria-hidden="true" /> Shortcuts</Button></div>
      <div className="grid grid-cols-1 gap-6 lg:grid-cols-12">
        <div className="min-w-0 lg:col-span-9">{list}</div>
        <div className="hidden lg:col-span-3 lg:block"><div className="sticky top-20 max-h-screen overflow-y-auto overscroll-contain">{hasSelection ? inspector : <div className="rounded-md border border-dashed border-border-default bg-surface-base p-6 text-sm text-text-muted">Select an applicant to see details.</div>}</div></div>
      </div>
      <Drawer open={inspectorOpen && hasSelection} onOpenChange={onInspectorOpenChange}>
        <DrawerContent className="lg:hidden">
          <DrawerHeader><DrawerTitle>Applicant details</DrawerTitle><DrawerDescription>View information and process the selected applicant.</DrawerDescription></DrawerHeader>
          <DrawerClose asChild><Button ref={closeButtonRef} className="absolute right-4 top-4" size="lg" variant="outline"><X className="size-ext-16" aria-hidden="true" /><span className="sr-only">Close</span></Button></DrawerClose>
          <div className="ui-mt-4 [&_[data-slot=button]]:min-h-control-lg">{inspector}</div>
        </DrawerContent>
      </Drawer>
      <Modal open={shortcutsOpen} title="Shortcuts" onClose={() => setShortcutsOpen(false)} footer={<Button onClick={() => setShortcutsOpen(false)}>Close guide</Button>}>
        <div className="ui-flex ui-flex-col ui-gap-4">
          <Button variant={enabled ? 'primary' : 'outline'} onClick={toggleEnabled} aria-pressed={enabled}>{enabled ? 'Turn off shortcuts' : 'Turn on shortcuts'}</Button>
          <dl className="ui-m-0 grid grid-cols-[auto_1fr] gap-x-4 gap-y-2 text-sm"><dt className="font-mono">J / K</dt><dd className="ui-m-0">Next / previous applicant</dd><dt className="font-mono">A</dt><dd className="ui-m-0">Approve applicant</dd><dt className="font-mono">W</dt><dd className="ui-m-0">Move to review (waitlist)</dd><dt className="font-mono">R</dt><dd className="ui-m-0">Reject applicant</dd></dl>
          <p className="ui-m-0 text-sm text-text-muted">Shortcuts only work in this area and stop while you type text.</p>
        </div>
      </Modal>
      <div className="sr-only" role="status" aria-live="polite">{announcement}</div>
    </div>
  );
}

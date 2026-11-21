import { useEffect, useState } from 'react';
import { Keyboard } from 'lucide-react';
import { Button } from '../../../components/ui/Button';
import { Input } from '../../../components/ui/Input';
import {
  Drawer,
  DrawerContent,
  DrawerDescription,
  DrawerHeader,
  DrawerTitle,
  DrawerTrigger,
} from '../../../components/ui/shadcn/drawer';
import type { AdminCheckInModel } from './useAdminCheckIn';

function ManualEntryForm({ model }: { model: AdminCheckInModel }) {
  const { manualInputRef, manualFieldError, describedByIds, manualInput, setManualInput,
    setManualFieldError, submitting, handleManualSubmit, availability } = model;
  return (
    <form className="ui-flex ui-flex-col ui-gap-3" onSubmit={handleManualSubmit} noValidate>
      <label className="ui-flex ui-flex-col ui-gap-2 ui-font-medium text-text-default" htmlFor="manual-ticket-id">
        Mã vé
        <Input
          ref={manualInputRef}
          id="manual-ticket-id"
          type="text"
          className="min-h-control-lg font-mono tracking-wide"
          placeholder="7A2F-9C10-BD63-E084-52AC"
          maxLength={64}
          autoComplete="off"
          autoCorrect="off"
          autoCapitalize="characters"
          spellCheck={false}
          disabled={availability.hardBlocked}
          aria-invalid={Boolean(manualFieldError) || undefined}
          aria-describedby={describedByIds || undefined}
          value={manualInput}
          onChange={(event) => { setManualInput(event.target.value); if (manualFieldError) setManualFieldError(null); }}
        />
      </label>
      <p id="manual-ticket-id-hint" className="ui-m-0 ui-text-xs text-text-muted">Nhập 20 ký tự 0–9, A–F. Có thể giữ hoặc bỏ dấu gạch ngang.</p>
      {manualFieldError ? <p id="manual-ticket-id-error" className="ui-m-0 ui-text-sm text-status-error-text" role="alert">{manualFieldError}</p> : null}
      <Button type="submit" aria-label="Check-in" size="lg" loading={submitting} disabled={availability.hardBlocked}>Xác nhận check-in</Button>
    </form>
  );
}

export function ManualEntryPanel({ model }: { model: AdminCheckInModel }) {
  const [desktop, setDesktop] = useState(() => typeof window !== 'undefined' && window.innerWidth >= 768);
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
          <h2 id="manual-entry-heading" className="ui-m-0 text-lg ui-font-semibold text-text-strong">Nhập thủ công</h2>
          <p className="ui-m-0 ui-mt-2 ui-text-sm text-text-muted">Dùng khi camera không khả dụng hoặc mã QR bị hỏng.</p>
        </div>
        <ManualEntryForm model={model} />
      </aside>
    );
  }

  return (
    <Drawer open={model.manualOpen} onOpenChange={model.setManualOpen}>
      <DrawerTrigger asChild>
        <Button variant="outline" size="lg" className="w-full">
          <Keyboard className="size-ext-16" aria-hidden="true" /> Nhập mã vé thủ công
        </Button>
      </DrawerTrigger>
      <DrawerContent>
        <DrawerHeader>
          <DrawerTitle>Nhập mã vé thủ công</DrawerTitle>
          <DrawerDescription>Dùng khi camera không khả dụng hoặc mã QR bị hỏng.</DrawerDescription>
        </DrawerHeader>
        <div className="ui-mt-4"><ManualEntryForm model={model} /></div>
      </DrawerContent>
    </Drawer>
  );
}

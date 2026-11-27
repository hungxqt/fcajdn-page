import { useState } from 'react';
import { Button } from '../../../components/ui/Button';
import { Input } from '../../../components/ui/Input';
import type { AdminCheckInModel } from './useAdminCheckIn';

function compactTicketCode(value: string): string {
  return value.replace(/[^0-9a-fA-F]/g, '').slice(0, 20).toUpperCase();
}

export function ManualEntryForm({ model, autoFocus = false }: { model: AdminCheckInModel; autoFocus?: boolean }) {
  const { manualInputRef, manualFieldError, describedByIds, manualInput, setManualInput,
    setManualFieldError, submitting, handleManualSubmit, availability } = model;
  const [pasteError, setPasteError] = useState(false);

  const updateInput = (value: string) => {
    const compact = compactTicketCode(value);
    setManualInput(compact.match(/.{1,4}/g)?.join('-') ?? '');
    if (manualFieldError) setManualFieldError(null);
    setPasteError(false);
  };

  const pasteTicketCode = async () => {
    const input = manualInputRef.current;
    try {
      const value = await navigator.clipboard.readText();
      if (input && input === manualInputRef.current && !input.disabled) {
        updateInput(value);
        input.focus();
      }
    } catch {
      if (input === manualInputRef.current) {
        setPasteError(true);
        input?.focus();
      }
    }
  };

  return (
    <form className="ui-flex ui-flex-col ui-gap-3" onSubmit={handleManualSubmit} noValidate>
      <label className="ui-flex ui-flex-col ui-gap-2 ui-font-medium text-text-default" htmlFor="manual-ticket-id">
        Ticket code
        <Input
          ref={manualInputRef}
          id="manual-ticket-id"
          type="text"
          autoFocus={autoFocus}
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
          onChange={(event) => {
            const input = event.currentTarget;
            const digitsBeforeCaret = compactTicketCode(input.value.slice(0, input.selectionStart ?? 0)).length;
            updateInput(input.value);
            const caret = digitsBeforeCaret + Math.floor(Math.max(0, digitsBeforeCaret - 1) / 4);
            requestAnimationFrame(() => {
              if (input === document.activeElement) input.setSelectionRange(caret, caret);
            });
          }}
          onKeyDown={(event) => {
            const input = event.currentTarget;
            const caret = input.selectionStart ?? 0;
            if (input.selectionEnd !== caret) return;
            if (event.key === 'Backspace' && manualInput[caret - 1] === '-') {
              input.setSelectionRange(caret - 2, caret);
            } else if (event.key === 'Delete' && manualInput[caret] === '-') {
              input.setSelectionRange(caret, caret + 2);
            }
          }}
        />
      </label>
      <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
        <Button type="button" variant="outline" className="min-h-control-lg" disabled={availability.hardBlocked} onClick={() => void pasteTicketCode()}>Paste</Button>
        <Button type="button" variant="outline" className="min-h-control-lg" disabled={availability.hardBlocked || !manualInput} onClick={() => { updateInput(''); manualInputRef.current?.focus(); }}>Clear</Button>
        <span className="ml-auto font-mono ui-text-sm tabular-nums text-text-muted">{compactTicketCode(manualInput).length}/20</span>
      </div>
      {pasteError ? <p className="ui-m-0 ui-text-sm text-status-error-text" role="status">Clipboard unavailable. Paste into the ticket code field.</p> : null}
      <p id="manual-ticket-id-hint" className="ui-m-0 ui-text-sm text-text-muted">Enter 20 characters from 0–9 and A–F. Dashes are optional.</p>
      {manualFieldError ? <p id="manual-ticket-id-error" className="ui-m-0 ui-text-sm text-status-error-text" role="alert">{manualFieldError}</p> : null}
      <Button type="submit" aria-label="Check-in" size="lg" loading={submitting} disabled={availability.hardBlocked}>Confirm check-in</Button>
    </form>
  );
}

import { Button } from '../../../components/ui/Button';
import { Input } from '../../../components/ui/Input';
import type { AdminCheckInModel } from './useAdminCheckIn';

export function ManualEntryForm({ model, autoFocus = false }: { model: AdminCheckInModel; autoFocus?: boolean }) {
  const { manualInputRef, manualFieldError, describedByIds, manualInput, setManualInput,
    setManualFieldError, submitting, handleManualSubmit, availability } = model;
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
          onChange={(event) => { setManualInput(event.target.value); if (manualFieldError) setManualFieldError(null); }}
        />
      </label>
      <p id="manual-ticket-id-hint" className="ui-m-0 ui-text-sm text-text-muted">Enter 20 characters from 0–9 and A–F. Dashes are optional.</p>
      {manualFieldError ? <p id="manual-ticket-id-error" className="ui-m-0 ui-text-sm text-status-error-text" role="alert">{manualFieldError}</p> : null}
      <Button type="submit" aria-label="Check-in" size="lg" loading={submitting} disabled={availability.hardBlocked}>Confirm check-in</Button>
    </form>
  );
}

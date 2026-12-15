import { useState, type FormEvent } from 'react';
import { Delete, KeyRound, LockOpen, LogOut } from 'lucide-react';
import { Alert } from '@/components/ui/Alert';
import { Button } from '@/components/ui/Button';
import { Modal } from '@/components/ui/Modal';
import { getFriendlyErrorMessage } from '@/lib/errors';
import { unlockKioskSession } from '@/lib/kioskApi';

const KEYPAD_DIGITS = ['1', '2', '3', '4', '5', '6', '7', '8', '9'];

export function KioskLockModal({
  open,
  eventId,
  eventTitle,
  onClose,
  onUnlocked,
  onClearOfflineAndLogout,
}: {
  open: boolean;
  eventId: string;
  eventTitle: string;
  onClose: () => void;
  onUnlocked: (clearOfflineCache: boolean) => Promise<void> | void;
  onClearOfflineAndLogout: () => Promise<void>;
}) {
  const [mode, setMode] = useState<'pin' | 'password'>('pin');
  const [pin, setPin] = useState('');
  const [password, setPassword] = useState('');
  const [clearCache, setClearCache] = useState(true);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const resetAndClose = () => {
    if (submitting) return;
    setPin('');
    setPassword('');
    setError(null);
    onClose();
  };

  const submitUnlock = async (e?: FormEvent) => {
    e?.preventDefault();
    setError(null);

    if (mode === 'pin' && !/^\d{6,8}$/.test(pin)) {
      setError('Enter the 6 to 8 digit kiosk exit PIN.');
      return;
    }
    if (mode === 'password' && !password) {
      setError('Enter your account password.');
      return;
    }

    setSubmitting(true);
    try {
      await unlockKioskSession(
        eventId,
        mode === 'pin'
          ? { method: 'pin', pin }
          : { method: 'password', password },
      );
      setPin('');
      setPassword('');
      await onUnlocked(clearCache);
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  const appendDigit = (digit: string) => {
    setError(null);
    setPin((prev) => (prev.length >= 8 ? prev : `${prev}${digit}`));
  };

  return (
    <Modal
      open={open}
      title={`Unlock Kiosk · ${eventTitle}`}
      size="sm"
      onClose={resetAndClose}
    >
      <div className="ui-flex ui-flex-col ui-gap-4">
        <p className="ui-m-0 text-sm text-text-muted">
          Enter the kiosk exit PIN to unlock admin tools, or switch to your account password.
        </p>

        {error ? <Alert tone="destructive">{error}</Alert> : null}

        {mode === 'pin' ? (
          <form onSubmit={submitUnlock} className="ui-flex ui-flex-col ui-gap-3">
            <label htmlFor="kiosk-unlock-pin-input" className="text-sm font-medium text-text-strong">
              Exit PIN (6 to 8 digits)
            </label>
            <input
              id="kiosk-unlock-pin-input"
              type="password"
              inputMode="numeric"
              autoComplete="one-time-code"
              maxLength={8}
              value={pin}
              onChange={(e) => setPin(e.target.value.replace(/\D+/g, '').slice(0, 8))}
              placeholder="••••••"
              className="h-12 rounded-md border border-solid border-border-default bg-surface-base px-3 text-center font-mono text-xl tracking-[0.4em] text-text-strong"
            />

            <div className="grid grid-cols-3 gap-2" role="group" aria-label="PIN keypad">
              {KEYPAD_DIGITS.map((digit) => (
                <Button
                  key={digit}
                  type="button"
                  variant="outline"
                  className="min-h-ext-48 text-lg font-semibold tabular-nums"
                  onClick={() => appendDigit(digit)}
                  disabled={submitting}
                >
                  {digit}
                </Button>
              ))}
              <Button
                type="button"
                variant="outline"
                className="min-h-ext-48 text-xs font-medium"
                onClick={() => {
                  setError(null);
                  setPin('');
                }}
                disabled={submitting || pin.length === 0}
              >
                Clear
              </Button>
              <Button
                type="button"
                variant="outline"
                className="min-h-ext-48 text-lg font-semibold tabular-nums"
                onClick={() => appendDigit('0')}
                disabled={submitting}
              >
                0
              </Button>
              <Button
                type="button"
                variant="outline"
                className="min-h-ext-48"
                aria-label="Backspace digit"
                onClick={() => setPin((prev) => prev.slice(0, -1))}
                disabled={submitting || pin.length === 0}
              >
                <Delete className="size-5" aria-hidden="true" />
              </Button>
            </div>

            <Button
              type="submit"
              variant="primary"
              className="min-h-ext-48 w-full text-base"
              disabled={submitting || pin.length < 6}
            >
              <LockOpen className="size-5" aria-hidden="true" />
              {submitting ? 'Verifying…' : 'Unlock kiosk'}
            </Button>
          </form>
        ) : (
          <form onSubmit={submitUnlock} className="ui-flex ui-flex-col ui-gap-3">
            <label htmlFor="kiosk-unlock-password-input" className="text-sm font-medium text-text-strong">
              Account password
            </label>
            <input
              id="kiosk-unlock-password-input"
              type="password"
              autoComplete="current-password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              className="h-12 rounded-md border border-solid border-border-default bg-surface-base px-3 text-base text-text-strong"
            />
            <Button
              type="submit"
              variant="primary"
              className="min-h-ext-48 w-full text-base"
              disabled={submitting || !password}
            >
              <KeyRound className="size-5" aria-hidden="true" />
              {submitting ? 'Verifying…' : 'Unlock with password'}
            </Button>
          </form>
        )}

        <label className="ui-flex ui-items-center ui-gap-2 text-xs text-text-muted">
          <input
            type="checkbox"
            checked={clearCache}
            onChange={(e) => setClearCache(e.target.checked)}
            className="size-4 shrink-0"
          />
          <span>Clear offline encrypted verification pack on unlock</span>
        </label>

        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 border-x-0 border-b-0 border-t border-solid border-border-hairline pt-3">
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="min-h-10"
            onClick={() => {
              setError(null);
              setMode((m) => (m === 'pin' ? 'password' : 'pin'));
            }}
            disabled={submitting}
          >
            {mode === 'pin' ? 'Use account password' : 'Use 6–8 digit PIN'}
          </Button>
          <Button
            type="button"
            variant="destructive-outline"
            size="sm"
            className="min-h-10"
            disabled={submitting}
            onClick={async () => {
              setSubmitting(true);
              try {
                await onClearOfflineAndLogout();
              } finally {
                setSubmitting(false);
              }
            }}
          >
            <LogOut className="size-4" aria-hidden="true" />
            Clear cache & sign out
          </Button>
        </div>
      </div>
    </Modal>
  );
}

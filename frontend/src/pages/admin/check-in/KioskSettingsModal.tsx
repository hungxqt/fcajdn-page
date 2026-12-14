import { useEffect, useState, type FormEvent } from 'react';
import { BADGE_LAYOUT_OPTIONS } from '@/components/admin/badges/badgeLayouts';
import { Alert } from '@/components/ui/Alert';
import { Button } from '@/components/ui/Button';
import { LoadingState } from '@/components/ui/Feedback';
import { Modal } from '@/components/ui/Modal';
import { getFriendlyErrorMessage } from '@/lib/errors';
import { getKioskConfig, upsertKioskConfig } from '@/lib/kioskApi';
import type { BadgeLayout, KioskConfigView } from '@/types/api';

export function KioskSettingsModal({
  open,
  eventId,
  eventTitle,
  initialConfig,
  onClose,
  onSaved,
}: {
  open: boolean;
  eventId: string;
  eventTitle: string;
  initialConfig?: KioskConfigView | null;
  onClose: () => void;
  onSaved?: (config: KioskConfigView) => void;
}) {
  if (!open) return null;
  return (
    <KioskSettingsModalBody
      key={`${eventId}:${initialConfig ? 'seed' : 'fetch'}`}
      eventId={eventId}
      eventTitle={eventTitle}
      initialConfig={initialConfig}
      onClose={onClose}
      onSaved={onSaved}
    />
  );
}

function KioskSettingsModalBody({
  eventId,
  eventTitle,
  initialConfig,
  onClose,
  onSaved,
}: {
  eventId: string;
  eventTitle: string;
  initialConfig?: KioskConfigView | null;
  onClose: () => void;
  onSaved?: (config: KioskConfigView) => void;
}) {
  const [config, setConfig] = useState<KioskConfigView | null>(initialConfig ?? null);
  const [loading, setLoading] = useState(!initialConfig && Boolean(eventId));
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [exitPin, setExitPin] = useState('');
  const [autoResetSeconds, setAutoResetSeconds] = useState(initialConfig?.auto_reset_seconds ?? 4);
  const [allowManualLookup, setAllowManualLookup] = useState(
    initialConfig?.allow_manual_lookup ?? true,
  );
  const [allowBadgePrint, setAllowBadgePrint] = useState(initialConfig?.allow_badge_print ?? true);
  const [defaultBadgeLayout, setDefaultBadgeLayout] = useState<BadgeLayout>(
    initialConfig?.default_badge_layout ?? 'a4_8up',
  );

  useEffect(() => {
    if (initialConfig || !eventId) return;
    const controller = new AbortController();
    void getKioskConfig(eventId, controller.signal)
      .then((loaded) => {
        setConfig(loaded);
        setAutoResetSeconds(loaded.auto_reset_seconds);
        setAllowManualLookup(loaded.allow_manual_lookup);
        setAllowBadgePrint(loaded.allow_badge_print);
        setDefaultBadgeLayout(loaded.default_badge_layout);
      })
      .catch((err) => {
        if ((err as Error)?.name === 'AbortError') return;
        setError(getFriendlyErrorMessage(err));
      })
      .finally(() => {
        if (!controller.signal.aborted) {
          setLoading(false);
        }
      });
    return () => controller.abort();
  }, [eventId, initialConfig]);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);

    if (!config?.has_exit_pin && !exitPin) {
      setError('Set a 6 to 8 numeric digit exit PIN before saving kiosk settings.');
      return;
    }
    if (exitPin && !/^\d{6,8}$/.test(exitPin)) {
      setError('Exit PIN must be 6 to 8 numeric digits.');
      return;
    }
    if (!Number.isInteger(autoResetSeconds) || autoResetSeconds < 2 || autoResetSeconds > 15) {
      setError('Auto-reset screen timeout must be between 2 and 15 seconds.');
      return;
    }

    setSaving(true);
    try {
      const saved = await upsertKioskConfig(eventId, {
        ...(exitPin ? { exit_pin: exitPin } : {}),
        auto_reset_seconds: autoResetSeconds,
        allow_manual_lookup: allowManualLookup,
        allow_badge_print: allowBadgePrint,
        default_badge_layout: defaultBadgeLayout,
      });
      setConfig(saved);
      setExitPin('');
      onSaved?.(saved);
      onClose();
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      open
      title={`Kiosk settings · ${eventTitle}`}
      size="md"
      onClose={onClose}
      footer={
        <>
          <Button type="button" variant="outline" onClick={onClose} disabled={saving}>
            Cancel
          </Button>
          <Button
            type="submit"
            form="kiosk-settings-form"
            variant="primary"
            disabled={loading || saving}
          >
            {saving ? 'Saving…' : 'Save kiosk settings'}
          </Button>
        </>
      }
    >
      {loading ? <LoadingState label="Loading kiosk settings…" /> : null}
      {error ? <Alert tone="destructive">{error}</Alert> : null}

      {!loading ? (
        <form id="kiosk-settings-form" onSubmit={handleSubmit} className="ui-flex ui-flex-col ui-gap-4">
          <div className="ui-flex ui-flex-col ui-gap-1">
            <label htmlFor="kiosk-exit-pin-input" className="text-sm font-medium text-text-strong">
              {config?.has_exit_pin ? 'Replace Kiosk Exit PIN (optional)' : 'Kiosk Exit PIN (required)'}
            </label>
            <input
              id="kiosk-exit-pin-input"
              type="password"
              inputMode="numeric"
              autoComplete="new-password"
              pattern="[0-9]{6,8}"
              maxLength={8}
              value={exitPin}
              onChange={(e) => setExitPin(e.target.value.replace(/\D+/g, '').slice(0, 8))}
              placeholder={config?.has_exit_pin ? 'Leave blank to keep existing PIN' : 'Enter 6 to 8 digits'}
              className="h-11 rounded-md border border-solid border-border-default bg-surface-base px-3 font-mono text-base tracking-widest text-text-strong"
            />
            <span className="text-xs text-text-muted">
              6 to 8 numeric digits required to unlock kiosk mode (stored as an Argon2id hash).
            </span>
          </div>

          <div className="ui-flex ui-flex-col ui-gap-1">
            <label htmlFor="kiosk-auto-reset-input" className="text-sm font-medium text-text-strong">
              Result screen auto-reset (seconds)
            </label>
            <input
              id="kiosk-auto-reset-input"
              type="number"
              min={2}
              max={15}
              value={autoResetSeconds}
              onChange={(e) => setAutoResetSeconds(Number(e.target.value))}
              className="h-11 rounded-md border border-solid border-border-default bg-surface-base px-3 text-base text-text-strong"
            />
            <span className="text-xs text-text-muted">
              Guest confirmation clears automatically after 2 to 15 seconds (default 4s).
            </span>
          </div>

          <div className="ui-flex ui-flex-col ui-gap-1">
            <label htmlFor="kiosk-badge-layout-select" className="text-sm font-medium text-text-strong">
              Default badge print layout
            </label>
            <select
              id="kiosk-badge-layout-select"
              value={defaultBadgeLayout}
              onChange={(e) => setDefaultBadgeLayout(e.target.value as BadgeLayout)}
              className="h-11 rounded-md border border-solid border-border-default bg-surface-base px-3 text-sm text-text-strong"
            >
              {BADGE_LAYOUT_OPTIONS.map((opt) => (
                <option key={opt.value} value={opt.value}>
                  {opt.label}
                </option>
              ))}
            </select>
          </div>

          <label className="ui-flex ui-items-start ui-gap-3 rounded-md border border-solid border-border-hairline p-3 text-sm text-text-default">
            <input
              type="checkbox"
              checked={allowManualLookup}
              onChange={(e) => setAllowManualLookup(e.target.checked)}
              className="mt-0.5 size-5 shrink-0"
            />
            <span>
              <strong className="block text-text-strong">Allow masked manual guest lookup</strong>
              <span className="text-xs text-text-muted">
                Requires 3+ characters and shows only masked email and ticket last 4 digits.
              </span>
            </span>
          </label>

          <label className="ui-flex ui-items-start ui-gap-3 rounded-md border border-solid border-border-hairline p-3 text-sm text-text-default">
            <input
              type="checkbox"
              checked={allowBadgePrint}
              onChange={(e) => setAllowBadgePrint(e.target.checked)}
              className="mt-0.5 size-5 shrink-0"
            />
            <span>
              <strong className="block text-text-strong">Allow 1-tap badge printing from kiosk</strong>
              <span className="text-xs text-text-muted">
                Prints only the currently checked-in guest&apos;s badge; batch export remains locked.
              </span>
            </span>
          </label>
        </form>
      ) : null}
    </Modal>
  );
}

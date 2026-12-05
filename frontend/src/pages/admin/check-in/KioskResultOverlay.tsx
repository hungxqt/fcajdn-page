import { AlertTriangle, CheckCircle2, Printer, XCircle } from 'lucide-react';
import { Button } from '@/components/ui/Button';
import { Badge } from '@/components/ui/Card';
import { participationRoleLabel } from '@/lib/tickets';
import type { ViewerParticipationType } from '@/types/api';

export type KioskBadgePrintTarget = {
  participationId: string | null;
  checkInId: string | null;
};

export type KioskResultState =
  | {
      kind: 'admitted' | 'already';
      participantName: string;
      participationType: ViewerParticipationType;
      participationId: string | null;
      checkInId: string | null;
      offlineQueued: boolean;
      checkedInAt: string;
    }
  | {
      kind: 'error';
      message: string;
    };

export function KioskResultOverlay({
  result,
  secondsLeft,
  allowBadgePrint,
  printingBadge,
  onPrintBadge,
  onDismiss,
}: {
  result: KioskResultState;
  secondsLeft: number;
  allowBadgePrint: boolean;
  printingBadge: boolean;
  onPrintBadge: (target: KioskBadgePrintTarget) => void;
  onDismiss: () => void;
}) {
  if (result.kind === 'error') {
    return (
      <section
        className="flex flex-col items-center justify-center gap-5 rounded-xl border-2 border-solid border-status-error-ring bg-status-error-surface p-8 text-center text-status-error-text shadow-overlay"
        data-testid="kiosk-result-overlay"
      >
        <XCircle className="size-16 shrink-0" aria-hidden="true" />
        <div className="space-y-2">
          <h2 className="ui-m-0 text-3xl font-bold">Check-in could not complete</h2>
          <p className="ui-m-0 text-lg">{result.message}</p>
        </div>
        <p className="ui-m-0 text-sm opacity-80">
          Screen clears automatically in {secondsLeft}s
        </p>
        <Button type="button" variant="outline" className="min-h-12 px-6 text-base" onClick={onDismiss}>
          Next guest
        </Button>
      </section>
    );
  }

  const isAdmitted = result.kind === 'admitted';
  const canPrintSingle =
    allowBadgePrint &&
    !result.offlineQueued &&
    Boolean(result.participationId || result.checkInId);

  return (
    <section
      className={`flex flex-col items-center justify-center gap-5 rounded-xl border-2 border-solid p-8 text-center shadow-overlay ${
        isAdmitted
          ? 'border-status-success-border bg-status-success-surface text-text-strong'
          : 'border-status-warning-border bg-status-warning-surface text-text-strong'
      }`}
      data-testid="kiosk-result-overlay"
    >
      {isAdmitted ? (
        <CheckCircle2 className="size-16 shrink-0" aria-hidden="true" />
      ) : (
        <AlertTriangle className="size-16 shrink-0" aria-hidden="true" />
      )}

      <div className="space-y-3">
        <Badge tone="ink">{participationRoleLabel(result.participationType)}</Badge>
        <h2 className="ui-m-0 text-3xl font-bold sm:text-4xl">
          {isAdmitted ? `Welcome, ${result.participantName}!` : `${result.participantName} is already checked in`}
        </h2>
        <p className="ui-m-0 text-base text-text-default">
          {result.offlineQueued
            ? 'Verified offline against encrypted ticket cache · queued for automatic sync.'
            : isAdmitted
              ? 'Registration verified. Have a great event!'
              : 'Ticket was previously scanned at check-in.'}
        </p>
      </div>

      <p className="ui-m-0 text-sm font-medium text-text-muted tabular-nums">
        {printingBadge ? 'Preparing badge print…' : `Resetting screen for next guest in ${secondsLeft}s`}
      </p>

      <div className="flex flex-wrap items-center justify-center gap-3">
        {canPrintSingle ? (
          <Button
            type="button"
            variant="primary"
            className="min-h-12 px-6 text-base"
            disabled={printingBadge}
            onClick={() =>
              onPrintBadge({
                participationId: result.participationId,
                checkInId: result.checkInId,
              })
            }
          >
            <Printer className="size-5" aria-hidden="true" />
            {printingBadge ? 'Loading badge…' : 'Print badge'}
          </Button>
        ) : null}
        <Button
          type="button"
          variant="outline"
          className="min-h-12 px-6 text-base"
          onClick={onDismiss}
        >
          Next guest
        </Button>
      </div>
    </section>
  );
}

import { AlertCircle, AlertTriangle, CheckCircle2, RotateCcw } from 'lucide-react';
import { Badge } from '../ui/Card';
import { Button } from '../ui/Button';
import { formatEventDateTime } from '../../lib/format';
import { formatTicketId, participationRoleLabel } from '../../lib/tickets';
import type { CheckInCredential, CheckInResponse } from '../../types/api';

export type CheckInSubmissionOutcome =
  | { kind: 'response'; response: CheckInResponse; credential: CheckInCredential }
  | { kind: 'uncertain'; message: string; credential: CheckInCredential }
  | { kind: 'error'; message: string; credential: CheckInCredential };

export function CheckInResult({
  outcome,
  submitting,
  onRetry,
  nextScanAction,
  compact = false,
}: {
  outcome: CheckInSubmissionOutcome | null;
  submitting: boolean;
  onRetry: (credential: CheckInCredential) => void;
  nextScanAction?: React.ReactNode;
  compact?: boolean;
}) {
  if (!outcome) return null;

  if (outcome.kind === 'response') {
    const { response } = outcome;
    const isNew = response.result === 'checked_in';
    const time = formatEventDateTime(response.check_in.checked_in_at);
    const sentence = isNew
      ? `${response.participant.name} đã check-in lúc ${time}`
      : `${response.participant.name} đã check-in trước đó lúc ${time}`;

    if (compact) {
      return (
        <aside
          className="glass-strong fixed bottom-7 right-7 z-40 max-w-modal rounded-md border border-solid border-border-default p-4 shadow-overlay"
          role="status"
          aria-live="polite"
        >
          <div className="ui-flex ui-items-center ui-gap-3 ui-text-sm text-text-strong">
            {isNew ? <CheckCircle2 className="size-6 shrink-0" aria-hidden="true" /> : <AlertTriangle className="size-6 shrink-0" aria-hidden="true" />}
            <strong>{sentence}</strong>
          </div>
        </aside>
      );
    }

    return (
      <section
        className={`ui-flex ui-flex-col ui-gap-4 rounded-md border border-solid bg-surface-base p-6 shadow-card ${isNew ? 'border-border-focus' : 'border-border-default bg-surface-muted'}`}
        role="status"
        aria-live="polite"
      >
        <div className="ui-flex ui-items-start ui-gap-3">
          {isNew ? <CheckCircle2 className="size-6 shrink-0" aria-hidden="true" /> : <AlertTriangle className="size-6 shrink-0" aria-hidden="true" />}
          <div className="min-w-0 ui-flex-1">
            <h3 className="ui-m-0 text-lg ui-font-semibold text-text-strong">
              {isNew ? 'Check-in thành công' : 'Đã check-in'}
            </h3>
            <p className="ui-m-0 ui-mt-2 ui-text-sm text-text-default">{sentence}</p>
            <div className="ui-mt-2 ui-flex ui-flex-wrap ui-items-center ui-gap-2">
              <span className="ui-font-semibold text-text-strong">{response.participant.name}</span>
              <Badge tone="ink">{participationRoleLabel(response.participant.type)}</Badge>
            </div>
          </div>
        </div>
        <dl className="ui-m-0 grid gap-x-4 gap-y-2 ui-text-sm text-text-muted sm:grid-cols-2">
          <div><dt className="ui-font-medium text-text-default">Mã vé</dt><dd className="ui-m-0 font-mono tabular-nums text-text-strong">{formatTicketId(response.ticket_id)}</dd></div>
          <div><dt className="ui-font-medium text-text-default">Phương thức</dt><dd className="ui-m-0">{response.check_in.method === 'qr' ? 'Quét mã QR' : 'Nhập mã vé'} · {response.check_in.checked_in_by.name}</dd></div>
        </dl>
        <p className="ui-m-0 ui-text-sm text-text-muted">Đối chiếu họ tên và vai trò với người đang có mặt tại cổng.</p>
        {nextScanAction ? <div className="ui-flex ui-flex-wrap ui-gap-3">{nextScanAction}</div> : null}
      </section>
    );
  }

  if (outcome.kind === 'uncertain') {
    return (
      <section className="ui-flex ui-flex-col ui-gap-4 rounded-md border border-solid border-border-focus bg-surface-muted p-6" role="alert">
        <div className="ui-flex ui-items-start ui-gap-3">
          <AlertTriangle className="size-6 shrink-0" aria-hidden="true" />
          <div className="min-w-0 ui-flex-1">
            <h3 className="ui-m-0 text-lg ui-font-semibold text-text-strong">{outcome.message}</h3>
            <p className="ui-m-0 ui-mt-2 ui-text-sm text-text-muted">Kết nối bị gián đoạn trước khi nhận phản hồi. Gửi lại cùng mã vé không tạo bản ghi trùng.</p>
          </div>
        </div>
        <div className="ui-flex ui-flex-wrap ui-gap-3">
          <Button size="lg" loading={submitting} onClick={() => onRetry(outcome.credential)}>
            <RotateCcw className="size-ext-16" aria-hidden="true" />
            <span>Thử lại cùng mã vé</span>
          </Button>
          {nextScanAction}
        </div>
      </section>
    );
  }

  return (
    <section className="ui-flex ui-flex-col ui-gap-3 rounded-md border border-solid border-status-error-ring bg-status-error-surface p-6 text-status-error-text" role="alert">
      <div className="ui-flex ui-items-start ui-gap-3">
        <AlertCircle className="size-6 shrink-0" aria-hidden="true" />
        <div className="min-w-0 ui-flex-1">
          <h3 className="ui-m-0 text-lg ui-font-semibold">Không thể check-in</h3>
          <p className="ui-m-0 ui-mt-2 ui-text-sm">{outcome.message}</p>
        </div>
      </div>
      {nextScanAction ? <div className="ui-flex ui-flex-wrap ui-gap-3">{nextScanAction}</div> : null}
    </section>
  );
}

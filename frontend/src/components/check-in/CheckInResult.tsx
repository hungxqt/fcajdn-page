import { AlertCircle, AlertTriangle, CheckCircle2, Clock, RotateCcw } from 'lucide-react';
import { Badge } from '../ui/Card';
import { Button } from '../ui/Button';
import { formatEventDateTime } from '../../lib/format';
import { formatTicketId, participationRoleLabel } from '../../lib/tickets';
import type { CheckInCredential, CheckInResponse } from '../../types/api';

export type CheckInSubmissionOutcome =
  | {
      kind: 'response';
      response: CheckInResponse;
      credential: CheckInCredential;
    }
  | {
      kind: 'uncertain';
      message: string;
      credential: CheckInCredential;
    }
  | {
      kind: 'error';
      message: string;
      credential: CheckInCredential;
    };

export function CheckInResult({
  outcome,
  submitting,
  onRetry,
  nextScanAction,
}: {
  outcome: CheckInSubmissionOutcome | null;
  submitting: boolean;
  onRetry: (credential: CheckInCredential) => void;
  nextScanAction?: React.ReactNode;
}) {
  if (!outcome) {
    return null;
  }

  if (outcome.kind === 'response') {
    const { response } = outcome;
    const isNew = response.result === 'checked_in';
    const methodLabel = response.check_in.method === 'qr' ? 'Quét mã QR' : 'Nhập mã vé';

    return (
      <section
        className={`checkin-result ${isNew ? 'checkin-result-success' : 'checkin-result-duplicate'}`}
        role="status"
        aria-live="polite"
      >
        <div className="checkin-result-header">
          {isNew ? (
            <CheckCircle2 size={22} className="checkin-notice-icon" aria-hidden="true" />
          ) : (
            <Clock size={22} className="checkin-notice-icon" aria-hidden="true" />
          )}
          <div className="checkin-notice-body">
            <h3 className="checkin-result-heading">
              {isNew ? 'Check-in thành công' : 'Đã check-in'}
            </h3>
            <div className="checkin-result-person">
              <span className="checkin-result-name">{response.participant.name}</span>
              <Badge tone="ink">{participationRoleLabel(response.participant.type)}</Badge>
            </div>
          </div>
        </div>

        <div className="checkin-result-meta">
          <div>
            Mã vé: <code className="checkin-result-code">{formatTicketId(response.ticket_id)}</code>
          </div>
          <div className="tabular-nums">
            {isNew ? 'Thời điểm ghi nhận: ' : 'Đã ghi nhận trước đó lúc: '}
            <strong>{formatEventDateTime(response.check_in.checked_in_at)}</strong> · Phương thức:{' '}
            {methodLabel} · Bởi: {response.check_in.checked_in_by.name}
          </div>
          <div>Vui lòng đối chiếu họ tên và vai trò với người đang có mặt tại cổng.</div>
        </div>

        {nextScanAction ? <div className="checkin-result-actions">{nextScanAction}</div> : null}
      </section>
    );
  }

  if (outcome.kind === 'uncertain') {
    return (
      <section
        className="checkin-result checkin-result-uncertain"
        role="status"
        aria-live="polite"
      >
        <div className="checkin-result-header">
          <AlertTriangle size={22} className="checkin-notice-icon" aria-hidden="true" />
          <div className="checkin-notice-body">
            <h3 className="checkin-result-heading">{outcome.message}</h3>
            <div className="checkin-result-meta">
              Kết nối bị gián đoạn trước khi nhận phản hồi. Gửi lại cùng mã vé sẽ tự động đối chiếu
              an toàn mà không tạo bản ghi trùng.
            </div>
          </div>
        </div>
        <div className="checkin-result-actions">
          <Button
            variant="primary"
            className="checkin-btn"
            loading={submitting}
            onClick={() => onRetry(outcome.credential)}
          >
            <RotateCcw size={16} aria-hidden="true" />
            <span>Thử lại cùng mã vé</span>
          </Button>
          {nextScanAction}
        </div>
      </section>
    );
  }

  return (
    <section className="checkin-result checkin-result-error" role="status" aria-live="polite">
      <div className="checkin-result-header">
        <AlertCircle size={22} className="checkin-notice-icon" aria-hidden="true" />
        <div className="checkin-notice-body">
          <h3 className="checkin-result-heading">Không thể check-in</h3>
          <div>{outcome.message}</div>
        </div>
      </div>
      {nextScanAction ? <div className="checkin-result-actions">{nextScanAction}</div> : null}
    </section>
  );
}

import { AlertCircle, AlertTriangle, CheckCircle2, Clock, RotateCcw } from 'lucide-react';
import { Badge } from '../ui/Card';
import { Button } from '../ui/Button';
import { useI18n } from '../../i18n/I18nContext';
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
  const { t } = useI18n();
  if (!outcome) {
    return null;
  }

  if (outcome.kind === 'response') {
    const { response } = outcome;
    const isNew = response.result === 'checked_in';
    const methodLabel =
      response.check_in.method === 'qr' ? t('checkIn.methods.qr') : t('checkIn.methods.manual');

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
              {isNew ? t('checkIn.outcomes.checked_in') : t('checkIn.outcomes.already_checked_in')}
            </h3>
            <div className="checkin-result-person">
              <span className="checkin-result-name">{response.participant.name}</span>
              <Badge tone="ink">{participationRoleLabel(response.participant.type)}</Badge>
            </div>
          </div>
        </div>

        <div className="checkin-result-meta">
          <div>
            {t('checkIn.labels.ticketCode')}{' '}
            <code className="checkin-result-code">{formatTicketId(response.ticket_id)}</code>
          </div>
          <div className="tabular-nums">
            {isNew ? t('checkIn.labels.checkedInAt') : t('checkIn.labels.alreadyCheckedInAt')}
            <strong>{formatEventDateTime(response.check_in.checked_in_at)}</strong>
            {t('checkIn.labels.methodPrefix')}
            {methodLabel}
            {t('checkIn.labels.byPrefix')}
            {response.check_in.checked_in_by.name}
          </div>
          <div>{t('checkIn.labels.verifyPerson')}</div>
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
            <div className="checkin-result-meta">{t('checkIn.labels.uncertainHelp')}</div>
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
            <span>{t('checkIn.labels.retrySameTicket')}</span>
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
          <h3 className="checkin-result-heading">{t('checkIn.outcomes.rejected')}</h3>
          <div>{outcome.message}</div>
        </div>
      </div>
      {nextScanAction ? <div className="checkin-result-actions">{nextScanAction}</div> : null}
    </section>
  );
}

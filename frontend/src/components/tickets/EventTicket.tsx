import { useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { AlertCircle, Check, CheckCircle2, Copy } from 'lucide-react';
import { QRCodeSVG } from 'qrcode.react';
import { useI18n } from '../../i18n/I18nContext';
import { Badge } from '../ui/Card';
import { Button } from '../ui/Button';
import { formatDateRange, formatEventDateTime } from '../../lib/format';
import {
  formatTicketId,
  participationRoleLabel,
  ticketBlockedReasonLabel,
} from '../../lib/tickets';
import type { TicketView } from '../../types/api';
import './tickets.css';

export function EventTicket({ ticket }: { ticket: TicketView }) {
  const { t } = useI18n();
  const [copyStatus, setCopyStatus] = useState<'idle' | 'copied' | 'failed'>('idle');
  const copyTimerRef = useRef<number | null>(null);

  const groupedTicketId = formatTicketId(ticket.ticket_id);
  const isEligible = ticket.admission_status === 'eligible';

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  const handleCopyTicketId = async () => {
    if (copyTimerRef.current !== null) {
      window.clearTimeout(copyTimerRef.current);
      copyTimerRef.current = null;
    }
    try {
      if (!navigator.clipboard || typeof navigator.clipboard.writeText !== 'function') {
        throw new Error('Clipboard unavailable');
      }
      await navigator.clipboard.writeText(groupedTicketId);
      setCopyStatus('copied');
      copyTimerRef.current = window.setTimeout(() => {
        setCopyStatus('idle');
        copyTimerRef.current = null;
      }, 3000);
    } catch {
      setCopyStatus('failed');
    }
  };

  return (
    <article className="ticket-card" aria-label={t('me.ticketUi.cardAria')}>
      <div className="ticket-header">
        <div className="ticket-badge-row">
          <div className="ticket-badge-group">
            <Badge tone="ink">{participationRoleLabel(ticket.participant.type)}</Badge>
            <Badge tone={isEligible ? 'neutral' : 'destructive'}>
              {isEligible ? t('me.ticketUi.eligibleBadge') : t('me.ticketUi.ineligibleBadge')}
            </Badge>
          </div>
          {ticket.checked_in_at ? <Badge tone="outline">{t('me.ticketUi.checkedInBadge')}</Badge> : null}
        </div>

        <Link to={`/events/${encodeURIComponent(ticket.event.id)}`} className="ticket-event-link">
          {ticket.event.title}
        </Link>

        <div className="ticket-meta-grid">
          <div className="ticket-meta-item">
            <span className="ticket-meta-label">{t('me.ticketUi.participantLabel')}</span>
            <span className="ticket-meta-value">{ticket.participant.name}</span>
          </div>
          <div className="ticket-meta-item">
            <span className="ticket-meta-label">{t('me.ticketUi.eventTimeLabel')}</span>
            <span className="ticket-meta-value tabular-nums">
              {formatDateRange(ticket.event.starts_at, ticket.event.ends_at)}
            </span>
          </div>
          <div className="ticket-meta-item">
            <span className="ticket-meta-label">{t('me.ticketUi.checkInWindowLabel')}</span>
            <span className="ticket-meta-value tabular-nums">
              {formatEventDateTime(ticket.check_in_opens_at)} –{' '}
              {formatEventDateTime(ticket.check_in_closes_at)}
            </span>
          </div>
          <div className="ticket-meta-item">
            <span className="ticket-meta-label">{t('me.ticketUi.checkInStatusLabel')}</span>
            <span className="ticket-meta-value tabular-nums">
              {ticket.checked_in_at
                ? t('me.ticketUi.checkedInValue')
                : t('me.ticketUi.notCheckedInValue')}
            </span>
          </div>
        </div>
      </div>

      <div className="ticket-body">
        {ticket.checked_in_at ? (
          <div className="ticket-checked-in-banner">
            <CheckCircle2 size={18} className="ticket-banner-icon" aria-hidden="true" />
            <div className="ticket-banner-content">
              <div className="ticket-banner-title">{t('me.ticketUi.checkedInBannerTitle')}</div>
              <div className="ticket-banner-desc tabular-nums">
                {t('me.ticketUi.checkedInBannerDesc', {
                  time: formatEventDateTime(ticket.checked_in_at),
                })}
              </div>
            </div>
          </div>
        ) : null}

        {isEligible ? (
          <div className="ticket-qr-section">
            <div className="ticket-qr-frame">
              <QRCodeSVG
                value={ticket.qr_payload}
                size={240}
                level="M"
                marginSize={4}
                bgColor="#FFFFFF"
                fgColor="#000000"
                title={t('me.ticketUi.qrTitle')}
                className="ticket-qr-svg"
              />
            </div>
            <p className="ticket-qr-caption">
              {t('me.ticketUi.qrCaption')}
            </p>
          </div>
        ) : (
          <div className="ticket-ineligible-banner" role="note">
            <AlertCircle size={18} className="ticket-banner-icon" aria-hidden="true" />
            <div className="ticket-banner-content">
              <div className="ticket-banner-title">{t('me.ticketUi.qrHiddenTitle')}</div>
              <div className="ticket-banner-desc">
                {ticketBlockedReasonLabel(ticket.blocked_reason)}
              </div>
            </div>
          </div>
        )}

        <div className="ticket-id-box">
          <span className="ticket-meta-label">{t('me.ticketUi.ticketIdLabel')}</span>
          <div className="ticket-id-row">
            <code className="ticket-id-code tabular-nums">{groupedTicketId}</code>
            <Button
              variant="outline"
              className="ticket-copy-btn"
              onClick={() => void handleCopyTicketId()}
            >
              {copyStatus === 'copied' ? (
                <>
                  <Check size={16} aria-hidden="true" />
                  <span>{t('common.copied')}</span>
                </>
              ) : (
                <>
                  <Copy size={16} aria-hidden="true" />
                  <span>{t('me.ticketUi.copyBtn')}</span>
                </>
              )}
            </Button>
          </div>
          {copyStatus === 'copied' ? (
            <div className="ticket-copy-status" role="status">
              {t('me.ticketUi.copiedStatus', { ticketId: groupedTicketId })}
            </div>
          ) : copyStatus === 'failed' ? (
            <div className="ticket-copy-status" role="status">
              {t('me.ticketUi.copyFailedStatus')}
            </div>
          ) : null}
        </div>
      </div>

      <div className="ticket-footer">
        <span className="tabular-nums">
          {t('me.ticketUi.issuedAt', { time: formatEventDateTime(ticket.issued_at) })}
        </span>
        <span>{t('me.ticketUi.footerNote')}</span>
      </div>
    </article>
  );
}

import { useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { AlertCircle, Check, CheckCircle2, Copy } from 'lucide-react';
import { QRCodeSVG } from 'qrcode.react';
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
    <article className="ticket-card" aria-label="Vé tham dự sự kiện">
      <div className="ticket-header">
        <div className="ticket-badge-row">
          <div className="ticket-badge-group">
            <Badge tone="ink">{participationRoleLabel(ticket.participant.type)}</Badge>
            <Badge tone={isEligible ? 'neutral' : 'destructive'}>
              {isEligible ? 'Vé hợp lệ' : 'Vé không còn hiệu lực'}
            </Badge>
          </div>
          {ticket.checked_in_at ? <Badge tone="outline">Đã điểm danh</Badge> : null}
        </div>

        <Link to={`/events/${encodeURIComponent(ticket.event.id)}`} className="ticket-event-link">
          {ticket.event.title}
        </Link>

        <div className="ticket-meta-grid">
          <div className="ticket-meta-item">
            <span className="ticket-meta-label">Người tham gia</span>
            <span className="ticket-meta-value">{ticket.participant.name}</span>
          </div>
          <div className="ticket-meta-item">
            <span className="ticket-meta-label">Thời gian sự kiện</span>
            <span className="ticket-meta-value tabular-nums">
              {formatDateRange(ticket.event.starts_at, ticket.event.ends_at)}
            </span>
          </div>
          <div className="ticket-meta-item">
            <span className="ticket-meta-label">Khung giờ mở check-in</span>
            <span className="ticket-meta-value tabular-nums">
              {formatEventDateTime(ticket.check_in_opens_at)} –{' '}
              {formatEventDateTime(ticket.check_in_closes_at)}
            </span>
          </div>
          <div className="ticket-meta-item">
            <span className="ticket-meta-label">Trạng thái check-in</span>
            <span className="ticket-meta-value tabular-nums">
              {ticket.checked_in_at ? 'Đã check-in' : 'Chưa check-in'}
            </span>
          </div>
        </div>
      </div>

      <div className="ticket-body">
        {ticket.checked_in_at ? (
          <div className="ticket-checked-in-banner">
            <CheckCircle2 size={18} className="ticket-banner-icon" aria-hidden="true" />
            <div className="ticket-banner-content">
              <div className="ticket-banner-title">Đã ghi nhận tham dự</div>
              <div className="ticket-banner-desc tabular-nums">
                Đã check-in lúc {formatEventDateTime(ticket.checked_in_at)}.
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
                title="Mã QR check-in"
                className="ticket-qr-svg"
              />
            </div>
            <p className="ticket-qr-caption">
              Đưa mã QR này hoặc đọc mã vé bên dưới cho Ban tổ chức khi check-in.
            </p>
          </div>
        ) : (
          <div className="ticket-ineligible-banner" role="note">
            <AlertCircle size={18} className="ticket-banner-icon" aria-hidden="true" />
            <div className="ticket-banner-content">
              <div className="ticket-banner-title">Mã QR đã bị ẩn do vé không còn hiệu lực</div>
              <div className="ticket-banner-desc">
                {ticketBlockedReasonLabel(ticket.blocked_reason)}
              </div>
            </div>
          </div>
        )}

        <div className="ticket-id-box">
          <span className="ticket-meta-label">Mã định danh vé (Ticket ID)</span>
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
                  <span>Đã sao chép</span>
                </>
              ) : (
                <>
                  <Copy size={16} aria-hidden="true" />
                  <span>Sao chép mã vé</span>
                </>
              )}
            </Button>
          </div>
          {copyStatus === 'copied' ? (
            <div className="ticket-copy-status" role="status">
              Đã sao chép mã vé {groupedTicketId} vào bộ nhớ tạm.
            </div>
          ) : copyStatus === 'failed' ? (
            <div className="ticket-copy-status" role="status">
              Không thể tự động sao chép. Vui lòng chọn và sao chép mã vé thủ công.
            </div>
          ) : null}
        </div>
      </div>

      <div className="ticket-footer">
        <span className="tabular-nums">Cấp lúc {formatEventDateTime(ticket.issued_at)}</span>
        <span>Chỉ dùng để đối chiếu điểm danh tại sự kiện</span>
      </div>
    </article>
  );
}

import { QRCodeSVG } from 'qrcode.react';
import { QR } from '@/lib/theme/palette.generated';
import type { BadgeItemView } from '@/types/api';

function shortTicketTail(ticketId: string | null): string | null {
  if (!ticketId) return null;
  const clean = ticketId.trim();
  if (clean.length <= 8) return clean;
  return `${clean.slice(0, 4)}…${clean.slice(-4)}`;
}

export function BadgeCard({
  badge,
  eventTitle,
  showSecondaryRole = true,
}: {
  badge: BadgeItemView;
  eventTitle: string;
  showSecondaryRole?: boolean;
}) {
  const ticketLabel = shortTicketTail(badge.ticket_id);

  return (
    <article
      className="badge-card"
      data-testid="badge-card"
      data-user-id={badge.user_id}
      data-badge-role={badge.role}
    >
      <header className="badge-card-header">
        <span className="badge-event-title">{eventTitle}</span>
        <div className="badge-role-group">
          <span className="badge-role-pill" data-badge-role={badge.role}>
            {badge.role_label}
          </span>
          {showSecondaryRole && badge.secondary_role_label ? (
            <span className="badge-secondary-pill">{badge.secondary_role_label}</span>
          ) : null}
        </div>
      </header>

      <div className="badge-card-body">
        <div className="badge-identity">
          <h3 className="badge-person-name">{badge.display_name}</h3>
          {badge.affiliation ? <p className="badge-affiliation">{badge.affiliation}</p> : null}
        </div>

        {badge.qr_payload ? (
          <div className="badge-qr-wrap">
            <QRCodeSVG
              value={badge.qr_payload}
              level="M"
              marginSize={1}
              bgColor={QR.background}
              fgColor={QR.foreground}
              role="img"
              aria-label={`Check-in QR code for ${badge.display_name}`}
              className="badge-qr-svg"
            />
            {ticketLabel ? <span className="badge-ticket-code">{ticketLabel}</span> : null}
          </div>
        ) : null}
      </div>

      <footer className="badge-card-footer">
        <span>{badge.checked_in ? 'Checked in' : 'Registered'}</span>
        {badge.role === 'staff' && !badge.qr_payload ? <span>Event Staff</span> : null}
      </footer>
    </article>
  );
}

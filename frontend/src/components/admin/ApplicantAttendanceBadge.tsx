import { Link } from 'react-router-dom';
import { AlertTriangle, CheckCircle2, Clock } from 'lucide-react';
import type { ApplicantAttendanceBriefView } from '../../types/api';

export interface ApplicantAttendanceBadgeProps {
  applicantId: string;
  attendance?: ApplicantAttendanceBriefView | null;
  compact?: boolean;
}

export function ApplicantAttendanceBadge({
  applicantId,
  attendance,
  compact = false,
}: ApplicantAttendanceBadgeProps) {
  const checkedIn = attendance?.checked_in_count ?? 0;
  const tracked = attendance?.tracked_completed_registered_count ?? 0;
  const noShow = attendance?.no_show_count ?? 0;
  const href = `/admin/users/${encodeURIComponent(applicantId)}`;

  if (tracked === 0 && checkedIn === 0) {
    return (
      <Link to={href} aria-label="No check-in history" className="badge badge-neutral attendance-badge-link">
        <Clock size={12} aria-hidden="true" />
        <span>{compact ? 'No check-ins' : 'No check-in history'}</span>
      </Link>
    );
  }

  if (noShow === 0) {
    return (
      <Link to={href} aria-label={`Check-ins: ${checkedIn} · 0 no-shows`} className="badge badge-ink attendance-badge-link">
        <CheckCircle2 size={12} aria-hidden="true" />
        <span className="tabular-nums">{compact ? `${checkedIn} check-ins · 0 no-shows` : `Check-ins: ${checkedIn} · 0 no-shows`}</span>
      </Link>
    );
  }

  return (
    <Link to={href} aria-label={`Check-ins: ${checkedIn} · No-shows: ${noShow}/${tracked} events`} className="badge badge-warning attendance-badge-link">
      <AlertTriangle size={12} aria-hidden="true" />
      <span className="tabular-nums">
        {compact ? `${checkedIn} check-ins · ${noShow}/${tracked} no-shows` : `Check-ins: ${checkedIn} · No-shows: ${noShow}/${tracked} events`}
      </span>
    </Link>
  );
}

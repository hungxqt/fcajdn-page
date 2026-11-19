import { Link } from 'react-router-dom';
import { AlertTriangle, CheckCircle2, Clock } from 'lucide-react';
import type { ApplicantAttendanceBriefView } from '../../types/api';

export interface ApplicantAttendanceBadgeProps {
  applicantId: string;
  attendance?: ApplicantAttendanceBriefView | null;
}

export function ApplicantAttendanceBadge({
  applicantId,
  attendance,
}: ApplicantAttendanceBadgeProps) {
  const checkedIn = attendance?.checked_in_count ?? 0;
  const tracked = attendance?.tracked_completed_registered_count ?? 0;
  const noShow = attendance?.no_show_count ?? 0;
  const href = `/admin/users/${encodeURIComponent(applicantId)}`;

  if (tracked === 0 && checkedIn === 0) {
    return (
      <Link to={href} className="badge badge-neutral attendance-badge-link">
        <Clock size={12} aria-hidden="true" />
        <span>Chưa có lịch sử điểm danh</span>
      </Link>
    );
  }

  if (noShow === 0) {
    return (
      <Link to={href} className="badge badge-ink attendance-badge-link">
        <CheckCircle2 size={12} aria-hidden="true" />
        <span className="tabular-nums">Điểm danh: {checkedIn} lần · 0 vắng mặt</span>
      </Link>
    );
  }

  return (
    <Link to={href} className="badge badge-warning attendance-badge-link">
      <AlertTriangle size={12} aria-hidden="true" />
      <span className="tabular-nums">
        Điểm danh: {checkedIn} lần · Vắng mặt: {noShow}/{tracked} sự kiện
      </span>
    </Link>
  );
}

import { Link } from 'react-router-dom';
import { AlertTriangle, CheckCircle2, Clock } from 'lucide-react';
import { useI18n } from '../../i18n/I18nContext';
import type { ApplicantAttendanceBriefView } from '../../types/api';

export interface ApplicantAttendanceBadgeProps {
  applicantId: string;
  attendance?: ApplicantAttendanceBriefView | null;
}

export function ApplicantAttendanceBadge({
  applicantId,
  attendance,
}: ApplicantAttendanceBadgeProps) {
  const { t } = useI18n();
  const checkedIn = attendance?.checked_in_count ?? 0;
  const tracked = attendance?.tracked_completed_registered_count ?? 0;
  const noShow = attendance?.no_show_count ?? 0;
  const href = `/admin/users/${encodeURIComponent(applicantId)}`;

  if (tracked === 0 && checkedIn === 0) {
    return (
      <Link to={href} className="badge badge-neutral attendance-badge-link">
        <Clock size={12} aria-hidden="true" />
        <span>{t('admin.registrations.attendanceBadge.empty')}</span>
      </Link>
    );
  }

  if (noShow === 0) {
    return (
      <Link to={href} className="badge badge-ink attendance-badge-link">
        <CheckCircle2 size={12} aria-hidden="true" />
        <span className="tabular-nums">
          {t('admin.registrations.attendanceBadge.clean', { checkedIn })}
        </span>
      </Link>
    );
  }

  return (
    <Link to={href} className="badge badge-warning attendance-badge-link">
      <AlertTriangle size={12} aria-hidden="true" />
      <span className="tabular-nums">
        {t('admin.registrations.attendanceBadge.withNoShow', { checkedIn, noShow, tracked })}
      </span>
    </Link>
  );
}

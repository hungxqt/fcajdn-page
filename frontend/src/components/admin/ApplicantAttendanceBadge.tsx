import { Link } from 'react-router-dom';
import { AlertTriangle, CheckCircle2, Clock } from 'lucide-react';
import type { ApplicantAttendanceBriefView } from '../../types/api';
import { useSafeAuthUser } from './useSafeAuthUser';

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
  const user = useSafeAuthUser();
  const checkedIn = attendance?.checked_in_count ?? 0;
  const tracked = attendance?.tracked_completed_registered_count ?? 0;
  const noShow = attendance?.no_show_count ?? 0;
  const hasHistory = tracked !== 0 || checkedIn !== 0;
  const { Icon, tone, label, compactText } = !hasHistory
    ? { Icon: Clock, tone: 'neutral', label: 'No check-in history', compactText: 'No check-ins' }
    : noShow === 0
      ? {
          Icon: CheckCircle2,
          tone: 'ink',
          label: `Check-ins: ${checkedIn} · 0 no-shows`,
          compactText: `${checkedIn} check-ins · 0 no-shows`,
        }
      : {
          Icon: AlertTriangle,
          tone: 'warning',
          label: `Check-ins: ${checkedIn} · No-shows: ${noShow}/${tracked} events`,
          compactText: `${checkedIn} check-ins · ${noShow}/${tracked} no-shows`,
        };
  const className = `badge badge-${tone}`;
  const content = (
    <>
      <Icon size={12} aria-hidden="true" />
      <span className={hasHistory ? 'tabular-nums' : undefined}>{compact ? compactText : label}</span>
    </>
  );

  return user?.role === 'admin' ? (
    <Link to={`/admin/users/${encodeURIComponent(applicantId)}`} aria-label={label} className={`${className} attendance-badge-link focus-visible:shadow-focus`}>
      {content}
    </Link>
  ) : (
    <span role="img" aria-label={label} className={className}>{content}</span>
  );
}

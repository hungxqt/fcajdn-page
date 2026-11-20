import { Check, CheckCircle2, Clock3, List, X } from 'lucide-react';
import type { HTMLAttributes } from 'react';
import { cn } from '@/lib/utils';

export type StatusBadgeState =
  | 'approved'
  | 'pending'
  | 'waitlist'
  | 'checked_in'
  | 'past'
  | 'declined'
  | 'canceled';

export interface StatusBadgeContext {
  status: string;
  effectiveStatus?: string | null;
  checkedInAt?: string | null;
  eventEndsAt?: string | null;
  now?: Date;
}

const statusMap: Record<string, StatusBadgeState> = {
  approved: 'approved',
  registered: 'approved',
  pending: 'pending',
  revision_requested: 'pending',
  waitlist: 'waitlist',
  waitlisted: 'waitlist',
  checked_in: 'checked_in',
  past: 'past',
  completed: 'past',
  event_completed: 'past',
  rejected: 'declined',
  declined: 'declined',
  cancelled: 'canceled',
  canceled: 'canceled',
  withdrawn: 'canceled',
  revoked: 'canceled',
};

// Kept here so this file remains the single source for backend-to-badge mapping (F-07).
// eslint-disable-next-line react-refresh/only-export-components
export function resolveStatusBadgeState({
  status,
  effectiveStatus,
  checkedInAt,
  eventEndsAt,
  now = new Date(),
}: StatusBadgeContext): StatusBadgeState {
  if (checkedInAt) return 'checked_in';

  // Binding resolution F-07: effective_status overrides status only for the exact expiry value.
  if (effectiveStatus === 'expired' && effectiveStatus !== status) return 'past';

  const mapped = statusMap[status];
  if (mapped) return mapped;

  if (eventEndsAt) {
    const endsAt = new Date(eventEndsAt);
    if (!Number.isNaN(endsAt.getTime()) && endsAt < now) return 'past';
  }

  return 'pending';
}

const stateConfig = {
  approved: {
    label: 'Đã duyệt',
    icon: Check,
    className: 'border-action-primary bg-action-primary text-text-inverse',
  },
  pending: {
    label: 'Chờ duyệt',
    icon: Clock3,
    className: 'border-border-default border-dashed bg-surface-base text-text-default',
  },
  waitlist: {
    label: 'Danh sách chờ',
    icon: List,
    className: 'border-border-default bg-surface-muted text-text-default',
  },
  checked_in: {
    label: 'Đã check-in',
    icon: CheckCircle2,
    className: 'border-2 border-border-focus bg-surface-base text-text-strong',
  },
  past: {
    label: 'Đã diễn ra',
    icon: Clock3,
    className: 'border-transparent bg-surface-muted text-text-muted',
  },
  declined: {
    label: 'Từ chối',
    icon: X,
    className: 'border-status-error-ring bg-status-error-surface text-status-error-text',
  },
  canceled: {
    label: 'Đã hủy',
    icon: X,
    className: 'border-status-error-ring bg-status-error-surface text-status-error-text',
  },
} satisfies Record<StatusBadgeState, { label: string; icon: typeof Check; className: string }>;

export interface StatusBadgeProps extends Omit<HTMLAttributes<HTMLSpanElement>, 'children'> {
  state?: StatusBadgeState;
  status?: string;
  effectiveStatus?: string | null;
  checkedInAt?: string | null;
  eventEndsAt?: string | null;
  label?: string;
}

export function StatusBadge({
  state,
  status,
  effectiveStatus,
  checkedInAt,
  eventEndsAt,
  label,
  className,
  ...rest
}: StatusBadgeProps) {
  const resolvedState =
    state ??
    resolveStatusBadgeState({
      status: status ?? 'pending',
      effectiveStatus,
      checkedInAt,
      eventEndsAt,
    });
  const config = stateConfig[resolvedState];
  const Icon = config.icon;
  const resolvedLabel =
    label ??
    (effectiveStatus === 'expired' && effectiveStatus !== status
      ? 'Đã hết hạn'
      : status === 'revision_requested'
        ? 'Cần chỉnh sửa'
        : config.label);

  return (
    <span
      className={cn(
        'inline-flex! box-border items-center! gap-1! rounded-lg border border-solid px-3! py-1! font-sans! text-xs! font-medium! leading-label',
        config.className,
        className,
      )}
      data-slot="status-badge"
      data-state={resolvedState}
      {...rest}
    >
      <Icon className="size-ext-16 shrink-0!" aria-hidden="true" />
      {resolvedLabel}
    </span>
  );
}

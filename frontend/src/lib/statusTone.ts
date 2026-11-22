/** Colour family for participation and proposal statuses (owner request: one colour per meaning). */
export type StatusTone = 'success' | 'warning' | 'info' | 'error' | 'done' | 'neutral';

const registrationTones: Record<string, StatusTone> = {
  registered: 'success',
  pending: 'warning',
  waitlisted: 'info',
  rejected: 'error',
  event_cancelled: 'error',
  event_completed: 'done',
  cancelled: 'neutral',
  waitlist_expired: 'neutral',
  application_expired: 'neutral',
};

const submissionTones: Record<string, StatusTone> = {
  approved: 'success',
  pending: 'warning',
  submitted: 'warning',
  revision_requested: 'info',
  rejected: 'error',
  revoked: 'error',
  event_cancelled: 'error',
  event_completed: 'done',
  completed: 'done',
  withdrawn: 'neutral',
};

export function registrationTone(effectiveStatus: string): StatusTone {
  return registrationTones[effectiveStatus] ?? 'neutral';
}

export function submissionTone(effectiveStatus: string): StatusTone {
  return submissionTones[effectiveStatus] ?? 'neutral';
}

export const statusToneClass: Record<StatusTone, string> = {
  success: 'border-status-success-border bg-status-success-surface text-status-success-text',
  warning: 'border-status-warning-border bg-status-warning-surface text-status-warning-text',
  info: 'border-status-info-border bg-status-info-surface text-status-info-text',
  error: 'border-status-error-ring bg-status-error-surface text-status-error-text',
  done: 'border-status-done-border bg-status-done-surface text-status-done-text',
  neutral: 'border-border-hairline bg-surface-muted text-text-muted',
};

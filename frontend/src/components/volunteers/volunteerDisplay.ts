import type { StatusTone } from '../../lib/statusTone';
import type { VolunteerAssignmentStatus, VolunteerRoleStatus } from '../../types/api';

export function volunteerAssignmentStatusLabel(status: VolunteerAssignmentStatus | string): string {
  switch (status) {
    case 'pending':
      return 'Pending review';
    case 'approved':
      return 'Approved';
    case 'declined':
      return 'Declined';
    case 'withdrawn':
      return 'Withdrawn';
    case 'completed':
      return 'Completed';
    case 'no_show':
      return 'No-show';
    default:
      return status;
  }
}

export function volunteerAssignmentTone(status: VolunteerAssignmentStatus | string): StatusTone {
  switch (status) {
    case 'approved':
    case 'completed':
      return 'success';
    case 'pending':
      return 'warning';
    case 'declined':
    case 'no_show':
      return 'error';
    case 'withdrawn':
      return 'neutral';
    default:
      return 'neutral';
  }
}

export function volunteerRoleStatusLabel(status: VolunteerRoleStatus | string): string {
  switch (status) {
    case 'open':
      return 'Open';
    case 'closed':
      return 'Closed';
    case 'archived':
      return 'Archived';
    default:
      return status;
  }
}

export function volunteerRoleTone(status: VolunteerRoleStatus | string): StatusTone {
  switch (status) {
    case 'open':
      return 'success';
    case 'closed':
      return 'warning';
    case 'archived':
      return 'neutral';
    default:
      return 'neutral';
  }
}

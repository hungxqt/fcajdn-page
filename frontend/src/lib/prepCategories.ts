import type { PrepAssigneeRoleLabel, PrepCategory, PrepTaskStatus } from '../types/api';

export const PREP_CATEGORIES: readonly PrepCategory[] = [
  'venue',
  'speakers',
  'av_tech',
  'comms_logistics',
  'event_day',
  'post_event',
];

export interface PrepCategoryMeta {
  value: PrepCategory;
  label: string;
  description: string;
}

export const PREP_CATEGORY_META: Record<PrepCategory, PrepCategoryMeta> = {
  venue: {
    value: 'venue',
    label: 'Venue',
    description: 'Room booking, seating layout, power, and building access',
  },
  speakers: {
    value: 'speakers',
    label: 'Speakers',
    description: 'Lineup confirmation, slide decks, and arrival briefing',
  },
  av_tech: {
    value: 'av_tech',
    label: 'AV & Tech',
    description: 'Projector, HDMI adapters, mics, Wi-Fi, kiosk, and live polls',
  },
  comms_logistics: {
    value: 'comms_logistics',
    label: 'Comms & Logistics',
    description: 'Attendee reminders, waitlist buffer, name badges, and catering',
  },
  event_day: {
    value: 'event_day',
    label: 'Event Day',
    description: 'Registration desk setup, banners, signage, and volunteer briefing',
  },
  post_event: {
    value: 'post_event',
    label: 'Post-Event',
    description: 'Photo album upload, recap publication, follow-up emails, and feedback',
  },
};

export const PREP_STATUS_LABELS: Record<PrepTaskStatus, string> = {
  todo: 'To do',
  in_progress: 'In progress',
  done: 'Done',
  skipped: 'Skipped',
};

export const PREP_ASSIGNEE_ROLE_LABELS: Record<PrepAssigneeRoleLabel, string> = {
  admin: 'Admin',
  co_organizer: 'Co-organizer',
  check_in_staff: 'Check-in staff',
};

export function formatPrepOffsetLabel(dueOffsetDays: number | null | undefined): string {
  if (dueOffsetDays === null || dueOffsetDays === undefined) {
    return 'No offset';
  }
  if (dueOffsetDays === 0) {
    return 'Event day (0d)';
  }
  if (dueOffsetDays < 0) {
    return `${Math.abs(dueOffsetDays)}d before`;
  }
  return `+${dueOffsetDays}d after`;
}

export function computeOffsetPreviewIso(
  startsAtIso: string | null | undefined,
  dueOffsetDays: number | null | undefined,
): string | null {
  if (!startsAtIso || dueOffsetDays === null || dueOffsetDays === undefined) {
    return null;
  }
  const baseMs = Date.parse(startsAtIso);
  if (Number.isNaN(baseMs)) {
    return null;
  }
  return new Date(baseMs + dueOffsetDays * 86_400_000).toISOString();
}

export interface PrepDueStatus {
  label: string;
  isOverdue: boolean;
}

const MS_PER_HOUR = 3_600_000;
const MS_PER_DAY = 86_400_000;

export function formatDueStatusLabel(
  dueAtIso: string | null | undefined,
  status: PrepTaskStatus,
  nowMs: number = Date.now(),
): PrepDueStatus | null {
  if (!dueAtIso) {
    return null;
  }
  const dueMs = Date.parse(dueAtIso);
  if (Number.isNaN(dueMs)) {
    return null;
  }
  if (status === 'done' || status === 'skipped') {
    return null;
  }

  const diffMs = dueMs - nowMs;
  if (diffMs < 0) {
    const elapsedMs = Math.abs(diffMs);
    if (elapsedMs >= MS_PER_DAY) {
      const days = Math.floor(elapsedMs / MS_PER_DAY);
      return { label: `Overdue ${days}d`, isOverdue: true };
    }
    if (elapsedMs >= MS_PER_HOUR) {
      const hours = Math.floor(elapsedMs / MS_PER_HOUR);
      return { label: `Overdue ${hours}h`, isOverdue: true };
    }
    return { label: 'Overdue', isOverdue: true };
  }

  if (diffMs >= MS_PER_DAY) {
    const days = Math.floor(diffMs / MS_PER_DAY);
    return { label: `Due in ${days}d`, isOverdue: false };
  }
  return { label: 'Due today', isOverdue: false };
}

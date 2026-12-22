import type { LucideIcon } from 'lucide-react';
import {
  Activity,
  Award,
  BarChart3,
  BookOpen,
  CalendarDays,
  ClipboardCheck,
  Layers,
  Lightbulb,
  Mail,
  QrCode,
  ScrollText,
  Settings,
  Trophy,
  UserCheck,
  Users,
  Webhook,
  ChartNoAxesCombined,
} from 'lucide-react';

export interface AdminNavItem {
  label: string;
  path: string;
  icon: LucideIcon;
  match: (pathname: string) => boolean;
  /** Shown only to admins who hold at least one capability of this kind (ADR-056, R3-3). */
  requires?: 'contributions';
}

export interface AdminNavGroup {
  label: string;
  items: AdminNavItem[];
}

const matchesSection = (section: string) => (pathname: string) => {
  const prefix = `/admin/${section}`;
  return pathname === prefix || pathname.startsWith(`${prefix}/`);
};

export const adminNavGroups: AdminNavGroup[] = [
  {
    label: 'Operations',
    items: [
      {
        label: 'Events',
        path: '/admin/events',
        icon: CalendarDays,
        match: matchesSection('events'),
      },
      {
        label: 'Series',
        path: '/admin/series',
        icon: Layers,
        match: matchesSection('series'),
      },
      {
        label: 'Analytics',
        path: '/admin/analytics',
        icon: BarChart3,
        match: matchesSection('analytics'),
      },
      {
        label: 'Check-in',
        path: '/admin/check-in',
        icon: QrCode,
        match: matchesSection('check-in'),
      },
    ],
  },
  {
    label: 'Reviews',
    items: [
      {
        label: 'Registrations',
        path: '/admin/registrations',
        icon: UserCheck,
        match: matchesSection('registrations'),
      },
      {
        label: 'Participation tracking',
        path: '/admin/participation-tracking',
        icon: ChartNoAxesCombined,
        match: matchesSection('participation-tracking'),
      },
      {
        label: 'Speaker proposals',
        path: '/admin/review',
        icon: ClipboardCheck,
        match: (pathname) =>
          matchesSection('review')(pathname) || matchesSection('submissions')(pathname),
      },
      {
        label: 'Topic bank',
        path: '/admin/topic-bank',
        icon: Lightbulb,
        match: matchesSection('topic-bank'),
      },
    ],
  },
  {
    label: 'Community',
    items: [
      {
        label: 'Users',
        path: '/admin/users',
        icon: Users,
        match: matchesSection('users'),
      },
      {
        label: 'Email log',
        path: '/admin/notifications',
        icon: Mail,
        match: matchesSection('notifications'),
      },
      {
        label: 'Sponsors',
        path: '/admin/sponsors',
        icon: Award,
        match: matchesSection('sponsors'),
      },
      {
        label: 'Manage resources',
        path: '/admin/resources',
        icon: BookOpen,
        match: matchesSection('resources'),
      },
      {
        label: 'Contributions',
        path: '/admin/contributions',
        icon: Trophy,
        match: matchesSection('contributions'),
        requires: 'contributions',
      },
    ],
  },
  {
    label: 'System',
    items: [
      {
        label: 'Settings',
        path: '/admin/settings',
        icon: Settings,
        match: matchesSection('settings'),
      },
      {
        label: 'ChatOps webhooks',
        path: '/admin/chatops',
        icon: Webhook,
        match: matchesSection('chatops'),
      },
      {
        label: 'System status',
        path: '/admin/health',
        icon: Activity,
        match: matchesSection('health'),
      },
      {
        label: 'Audit log',
        path: '/admin/audit-logs',
        icon: ScrollText,
        match: matchesSection('audit-logs'),
      },
    ],
  },
];

export function activeAdminPath(pathname: string): string | null {
  for (const group of adminNavGroups) {
    const activeItem = group.items.find((item) => item.match(pathname));
    if (activeItem) return activeItem.path;
  }
  return null;
}

export type EventSubNavKey =
  | 'event-details'
  | 'registrations'
  | 'check-in'
  | 'proposal-review'
  | 'email-log';

export function getEventIdFromLocation(pathname: string, search: string): string | null {
  const eventPathMatch = /^\/admin\/events\/([^/]+)(?:\/edit)?\/?$/.exec(pathname);
  if (eventPathMatch?.[1] && eventPathMatch[1] !== 'new') {
    try {
      return decodeURIComponent(eventPathMatch[1]);
    } catch {
      return eventPathMatch[1];
    }
  }

  const params = new URLSearchParams(search);
  if (pathname.replace(/\/$/, '') === '/admin/check-in') {
    return params.get('event_id')?.trim() || params.get('event')?.trim() || null;
  }
  return params.get('event_id');
}

export function getEventSubNavKey(pathname: string): EventSubNavKey | null {
  const path = pathname.replace(/\/$/, '');
  if (/^\/admin\/events\/(?!new$)[^/]+$/.test(path)) return 'event-details';
  if (path === '/admin/registrations') return 'registrations';
  if (path === '/admin/check-in') return 'check-in';
  if (path === '/admin/review') return 'proposal-review';
  if (path === '/admin/notifications') return 'email-log';
  return null;
}

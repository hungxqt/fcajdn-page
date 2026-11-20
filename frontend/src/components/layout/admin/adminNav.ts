import type { LucideIcon } from 'lucide-react';
import {
  Activity,
  CalendarDays,
  ClipboardCheck,
  ListOrdered,
  Mail,
  QrCode,
  ScrollText,
  Settings,
  UserCheck,
  Users,
} from 'lucide-react';

export interface AdminNavItem {
  label: string;
  path: string;
  icon: LucideIcon;
  match: (pathname: string) => boolean;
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
    label: 'Vận hành',
    items: [
      {
        label: 'Sự kiện',
        path: '/admin/events',
        icon: CalendarDays,
        match: matchesSection('events'),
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
    label: 'Duyệt hồ sơ',
    items: [
      {
        label: 'Đăng ký',
        path: '/admin/registrations',
        icon: UserCheck,
        match: matchesSection('registrations'),
      },
      {
        label: 'Danh sách chờ',
        path: '/admin/waitlist',
        icon: ListOrdered,
        match: matchesSection('waitlist'),
      },
      {
        label: 'Bài nộp speaker',
        path: '/admin/review',
        icon: ClipboardCheck,
        match: (pathname) =>
          matchesSection('review')(pathname) || matchesSection('submissions')(pathname),
      },
    ],
  },
  {
    label: 'Cộng đồng',
    items: [
      {
        label: 'Người dùng',
        path: '/admin/users',
        icon: Users,
        match: matchesSection('users'),
      },
      {
        label: 'Thông báo',
        path: '/admin/notifications',
        icon: Mail,
        match: matchesSection('notifications'),
      },
    ],
  },
  {
    label: 'Hệ thống',
    items: [
      {
        label: 'Cài đặt',
        path: '/admin/settings',
        icon: Settings,
        match: matchesSection('settings'),
      },
      {
        label: 'Sức khỏe hệ thống',
        path: '/admin/health',
        icon: Activity,
        match: matchesSection('health'),
      },
      {
        label: 'Nhật ký kiểm toán',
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
  | 'overview'
  | 'registrations'
  | 'waitlist'
  | 'check-in'
  | 'submissions'
  | 'email';

export function getEventIdFromLocation(pathname: string, search: string): string | null {
  const eventPathMatch = /^\/admin\/events\/([^/]+)(?:\/edit)?\/?$/.exec(pathname);
  if (eventPathMatch?.[1] && eventPathMatch[1] !== 'new') {
    try {
      return decodeURIComponent(eventPathMatch[1]);
    } catch {
      return eventPathMatch[1];
    }
  }

  return new URLSearchParams(search).get('event_id');
}

export function getEventSubNavKey(pathname: string): EventSubNavKey | null {
  if (/^\/admin\/events\/[^/]+(?:\/edit)?\/?$/.test(pathname)) return 'overview';
  if (pathname === '/admin/registrations' || pathname.startsWith('/admin/registrations/')) {
    return 'registrations';
  }
  if (pathname === '/admin/waitlist' || pathname.startsWith('/admin/waitlist/')) return 'waitlist';
  if (pathname === '/admin/check-in' || pathname.startsWith('/admin/check-in/')) return 'check-in';
  if (
    pathname === '/admin/review' ||
    pathname.startsWith('/admin/review/') ||
    pathname.startsWith('/admin/submissions/')
  ) {
    return 'submissions';
  }
  if (pathname === '/admin/notifications' || pathname.startsWith('/admin/notifications/')) {
    return 'email';
  }
  return null;
}

import { useCallback, useEffect, useState } from 'react';
import { Bell, CheckCheck } from 'lucide-react';
import { Link, useNavigate } from 'react-router-dom';
import { useAuth } from '@/context/AuthContext';
import { useEventStream } from '@/hooks/useEventStream';
import {
  listMyNotifications,
  markAllNotificationsRead,
  markNotificationRead,
} from '@/lib/api';
import { formatEventDateTime } from '@/lib/format';
import {
  emitNotificationsChanged,
  NOTIFICATIONS_SYNC_EVENT,
} from '@/lib/notificationEvents';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/shadcn/dropdown-menu';
import type { UserNotificationView } from '@/types/api';

function isSafeInternalPath(path: string | null | undefined): string {
  if (typeof path !== 'string') return '/me/notifications';
  if (path.startsWith('/') && !path.startsWith('//') && !path.includes('\\')) {
    return path;
  }
  return '/me/notifications';
}

export function NotificationBell() {
  const { user } = useAuth();
  const navigate = useNavigate();
  const [items, setItems] = useState<UserNotificationView[]>([]);
  const [unreadCount, setUnreadCount] = useState(0);
  const [open, setOpen] = useState(false);

  const loadPreview = useCallback(
    async (signal?: AbortSignal) => {
      if (!user) {
        setItems([]);
        setUnreadCount(0);
        return;
      }
      try {
        const res = await listMyNotifications({ page: 1, page_size: 8, signal });
        if (!signal?.aborted) {
          setItems(Array.isArray(res?.data) ? res.data : []);
          setUnreadCount(typeof res?.unread_count === 'number' ? res.unread_count : 0);
        }
      } catch {
        // Non-blocking header enhancement; silently ignore unavailable endpoints or aborts.
      }
    },
    [user],
  );

  useEffect(() => {
    if (!user) {
      return undefined;
    }
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadPreview(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadPreview, user]);

  useEffect(() => {
    if (typeof window === 'undefined') return undefined;
    const handler = (event: Event) => {
      const detail = (event as CustomEvent<{ unreadCount?: number }>).detail;
      if (typeof detail?.unreadCount === 'number') {
        setUnreadCount(detail.unreadCount);
      }
      if (open) {
        void loadPreview();
      }
    };
    window.addEventListener(NOTIFICATIONS_SYNC_EVENT, handler);
    return () => window.removeEventListener(NOTIFICATIONS_SYNC_EVENT, handler);
  }, [loadPreview, open]);

  useEventStream({
    module: 'realtime.announcements',
    topics: ['me:notifications'],
    enabled: Boolean(user),
    onEvent: () => {
      void loadPreview();
    },
    onResync: () => {
      void loadPreview();
    },
  });

  if (!user) return null;

  const handleOpenChange = (nextOpen: boolean) => {
    setOpen(nextOpen);
    if (nextOpen) {
      void loadPreview();
    }
  };

  const handleSelectItem = async (item: UserNotificationView) => {
    if (!item.read) {
      try {
        const res = await markNotificationRead(item.id);
        setUnreadCount(res.unread_count);
        setItems((prev) =>
          prev.map((row) => (row.id === item.id ? res.notification : row)),
        );
        emitNotificationsChanged(res.unread_count);
      } catch {
        // Navigation still proceeds.
      }
    }
    setOpen(false);
    navigate(isSafeInternalPath(item.target_path));
  };

  const handleMarkAllRead = async () => {
    try {
      const res = await markAllNotificationsRead();
      setUnreadCount(res.unread_count);
      setItems((prev) => prev.map((row) => ({ ...row, read: true })));
      emitNotificationsChanged(res.unread_count);
    } catch {
      // Best-effort mark all read.
    }
  };

  return (
    <DropdownMenu open={open} onOpenChange={handleOpenChange}>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          data-slot="notification-bell-trigger"
          aria-label={
            unreadCount > 0 ? `Notifications (${unreadCount} unread)` : 'Notifications'
          }
          className="relative ui-m-0 ui-inline-flex h-control-lg w-control-lg ui-items-center ui-justify-center rounded-lg border-0 bg-transparent p-0 text-text-default outline-hidden transition-colors duration-instant hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none"
        >
          <Bell aria-hidden="true" className="size-5" />
          {unreadCount > 0 ? (
            <span
              data-slot="notification-bell-badge"
              className="pointer-events-none absolute right-1 top-1 ui-inline-flex h-4 min-w-4 ui-items-center ui-justify-center rounded-full bg-action-primary px-1 text-[11px] font-semibold leading-none text-text-inverse tabular-nums"
              aria-hidden="true"
            >
              {unreadCount > 99 ? '99+' : unreadCount}
            </span>
          ) : null}
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-80">
        <DropdownMenuLabel className="ui-flex ui-items-center ui-justify-between ui-gap-2 normal-case tracking-normal">
          <span className="font-semibold text-text-strong">
            Notifications{unreadCount > 0 ? ` (${unreadCount})` : ''}
          </span>
          {unreadCount > 0 ? (
            <button
              type="button"
              data-slot="notification-mark-read"
              className="ui-inline-flex ui-items-center ui-gap-1 border-0 bg-transparent p-0 ui-text-xs font-medium text-text-muted underline hover:text-text-strong"
              onClick={() => void handleMarkAllRead()}
            >
              <CheckCheck className="size-3.5" aria-hidden="true" />
              Mark all read
            </button>
          ) : null}
        </DropdownMenuLabel>
        <DropdownMenuSeparator />
        {items.length === 0 ? (
          <div className="px-3 py-4 text-center text-xs text-text-muted">
            No notifications yet.
          </div>
        ) : (
          items.map((item) => (
            <DropdownMenuItem
              key={item.id}
              onSelect={() => void handleSelectItem(item)}
              className="flex flex-col items-start gap-0.5 py-2"
            >
              <div className="flex w-full items-center justify-between gap-2">
                <span className={item.read ? 'font-normal text-text-muted' : 'font-semibold text-text-strong'}>
                  {item.title}
                </span>
                {!item.read ? (
                  <span className="size-2 shrink-0 rounded-full bg-action-primary" aria-hidden="true" />
                ) : null}
              </div>
              <span className="line-clamp-2 text-xs text-text-muted">{item.body}</span>
              <span className="font-mono text-[11px] text-text-subtle">
                {formatEventDateTime(item.created_at)}
              </span>
            </DropdownMenuItem>
          ))
        )}
        <DropdownMenuSeparator />
        <DropdownMenuItem asChild>
          <Link to="/me/notifications" className="justify-center font-medium">
            View all notifications
          </Link>
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

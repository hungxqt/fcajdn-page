export const NOTIFICATIONS_SYNC_EVENT = 'eventhub-notifications-changed';

export function emitNotificationsChanged(unreadCount?: number): void {
  if (typeof window === 'undefined') return;
  window.dispatchEvent(
    new CustomEvent(NOTIFICATIONS_SYNC_EVENT, { detail: { unreadCount } }),
  );
}

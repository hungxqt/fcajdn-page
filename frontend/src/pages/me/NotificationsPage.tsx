import { useCallback, useEffect, useRef, useState } from 'react';
import { Check, CheckCheck, ExternalLink } from 'lucide-react';
import { Link } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import { emitNotificationsChanged } from '../../lib/notificationEvents';
import { AccountFrame } from '../../components/me/AccountFrame';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { PaginatedList } from '../../components/ui/PaginatedList';
import { Toggle } from '../../components/ui/Toggle';
import {
  listMyNotifications,
  markAllNotificationsRead,
  markNotificationRead,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { ACCOUNT_PATHS } from '../../lib/redirect';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { UserNotificationListResponse, UserNotificationView } from '../../types/api';

function safeTargetPath(path: string | null | undefined): string | null {
  if (typeof path !== 'string') return null;
  if (path.startsWith('/') && !path.startsWith('//') && !path.includes('\\')) {
    return path;
  }
  return null;
}

export function NotificationsPage() {
  useDocumentTitle('Notifications');

  const [unreadOnly, setUnreadOnly] = useState(false);
  const [page, setPage] = useState(1);
  const [result, setResult] = useState<UserNotificationListResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busyAll, setBusyAll] = useState(false);
  const [markingId, setMarkingId] = useState<string | null>(null);
  const resultRef = useRef(result);
  useEffect(() => {
    resultRef.current = result;
  }, [result]);

  const load = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      const skipSpinner = silent && resultRef.current !== null;
      if (!skipSpinner) {
        setLoading(true);
        setError(null);
      }
      try {
        const res = await listMyNotifications({
          unread_only: unreadOnly,
          page,
          page_size: 20,
          signal,
        });
        if (!signal?.aborted) {
          setResult(res);
          setError(null);
          emitNotificationsChanged(res.unread_count);
        }
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (!signal?.aborted && !skipSpinner) {
          setError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted && !skipSpinner) {
          setLoading(false);
        }
      }
    },
    [page, unreadOnly],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void load(controller.signal);
      }
    });
    return () => controller.abort();
  }, [load]);

  useEventStream({
    module: 'realtime.announcements',
    topics: ['me:notifications'],
    onEvent: () => void load(undefined, true),
    onResync: () => void load(undefined, true),
  });

  const handleMarkRead = async (item: UserNotificationView) => {
    if (item.read) return;
    setMarkingId(item.id);
    try {
      const res = await markNotificationRead(item.id);
      setResult((prev) =>
        prev
          ? {
              ...prev,
              unread_count: res.unread_count,
              data: prev.data.map((row) => (row.id === item.id ? res.notification : row)),
            }
          : prev,
      );
      emitNotificationsChanged(res.unread_count);
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setMarkingId(null);
    }
  };

  const handleMarkAllRead = async () => {
    setBusyAll(true);
    try {
      const res = await markAllNotificationsRead();
      emitNotificationsChanged(res.unread_count);
      await load();
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setBusyAll(false);
    }
  };

  const unreadCount = result?.unread_count ?? 0;

  return (
    <AccountFrame>
      <div className="ui-flex ui-flex-col ui-gap-6">
        <header className="ui-flex ui-flex-wrap ui-items-end ui-justify-between ui-gap-4">
          <div>
            <h1 className="ui-m-0 text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">
              Notifications
            </h1>
            <p className="ui-m-0 ui-mt-2 text-sm text-text-muted">
              Registration approvals, speaker updates, and event announcements.
            </p>
          </div>
          {unreadCount > 0 ? (
            <Button
              size="sm"
              variant="outline"
              loading={busyAll}
              onClick={() => void handleMarkAllRead()}
            >
              <CheckCheck className="size-4" aria-hidden="true" />
              Mark all read
            </Button>
          ) : null}
        </header>

        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
          <div className="ui-flex ui-gap-1 rounded-lg bg-surface-muted p-1" role="tablist" aria-label="Notification filter">
            <Toggle
              role="tab"
              variant="tab"
              selected={!unreadOnly}
              aria-selected={!unreadOnly}
              onClick={() => {
                setUnreadOnly(false);
                setPage(1);
              }}
            >
              All
            </Toggle>
            <Toggle
              role="tab"
              variant="tab"
              selected={unreadOnly}
              aria-selected={unreadOnly}
              onClick={() => {
                setUnreadOnly(true);
                setPage(1);
              }}
            >
              Unread ({unreadCount})
            </Toggle>
          </div>
          <Button asChild size="sm" variant="secondary">
            <Link to={ACCOUNT_PATHS.notifications + '#notifications'}>Email preferences</Link>
          </Button>
        </div>

        {loading && !result ? (
          <LoadingState label="Loading notifications..." />
        ) : error ? (
          <Alert
            tone="destructive"
            title="Could not load notifications"
            action={
              <Button size="sm" variant="secondary" onClick={() => void load()}>
                Try again
              </Button>
            }
          >
            {error}
          </Alert>
        ) : !result || result.data.length === 0 ? (
          <EmptyState
            title={unreadOnly ? 'All caught up' : 'No notifications yet'}
            description={
              unreadOnly
                ? 'You have read all of your notifications.'
                : 'Updates about your event registrations and speaker proposals appear here.'
            }
          />
        ) : (
          <PaginatedList meta={result.meta} onPageChange={setPage}>
            <ul role="list" aria-label="Notifications" className="ui-m-0 list-none rounded-md border border-solid border-border-hairline bg-surface-base p-0">
              {result.data.map((item) => {
                const target = safeTargetPath(item.target_path);
                return (
                  <li key={item.id} className="border-x-0 border-t-0 border-b border-solid border-border-hairline px-4 py-3 last:border-b-0">
                    <div className="ui-flex ui-flex-col ui-gap-2 sm:flex-row sm:items-start sm:justify-between">
                      <div className="min-w-0 ui-flex-1">
                        <div className="ui-flex ui-flex-wrap ui-items-baseline ui-gap-2">
                          <h2 className="ui-m-0 min-w-0 wrap-anywhere text-base font-semibold text-text-strong">
                            {item.title}
                          </h2>
                          {!item.read ? <Badge tone="ink">Unread</Badge> : null}
                          <time dateTime={item.created_at} className="text-xs text-text-subtle tabular-nums">
                            {formatEventDateTime(item.created_at)}
                          </time>
                        </div>
                        <p className="ui-m-0 pt-1 wrap-anywhere text-sm text-text-default">{item.body}</p>
                      </div>
                      <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                        {!item.read ? (
                          <Button
                            size="sm"
                            variant="outline"
                            loading={markingId === item.id}
                            onClick={() => void handleMarkRead(item)}
                          >
                            <Check className="size-4" aria-hidden="true" />
                            Mark read
                          </Button>
                        ) : null}
                        {target ? (
                          <Button
                            asChild
                            size="sm"
                            variant="secondary"
                            onClick={() => {
                              if (!item.read) {
                                void handleMarkRead(item);
                              }
                            }}
                          >
                            <Link to={target}>
                              Open
                              <ExternalLink className="size-3.5" aria-hidden="true" />
                            </Link>
                          </Button>
                        ) : null}
                      </div>
                    </div>
                  </li>
                );
              })}
            </ul>
          </PaginatedList>
        )}
      </div>
    </AccountFrame>
  );
}

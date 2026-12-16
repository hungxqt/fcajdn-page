import { useCallback, useLayoutEffect, useRef, useState } from 'react';
import { Check, CheckCheck, ExternalLink } from 'lucide-react';
import { Link, useSearchParams } from 'react-router-dom';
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

  const [searchParams, setSearchParams] = useSearchParams();
  const unreadOnly = searchParams.get('tab') === 'unread';
  const parsedPage = Number(searchParams.get('page'));
  const page = Number.isSafeInteger(parsedPage) && parsedPage > 0 ? parsedPage : 1;

  function selectUnread(nextUnread: boolean) {
    if (nextUnread === unreadOnly) return;
    const next = new URLSearchParams(searchParams);
    if (nextUnread) next.set('tab', 'unread');
    else next.delete('tab');
    next.delete('page');
    setSearchParams(next);
  }

  const selectPage = useCallback((nextPage: number, replace = false) => {
    setSearchParams((current) => {
      const next = new URLSearchParams(current);
      if (nextPage > 1) next.set('page', String(nextPage));
      else next.delete('page');
      return next;
    }, { replace });
  }, [setSearchParams]);

  const [result, setResult] = useState<{
    requestKey: string;
    unreadOnly: boolean;
    response: UserNotificationListResponse;
  } | null>(null);
  const [loadError, setLoadError] = useState<{ requestKey: string; message: string } | null>(null);
  const [mutationError, setMutationError] = useState<string | null>(null);
  const [unreadCount, setUnreadCount] = useState(0);
  const [busyAll, setBusyAll] = useState(false);
  const [markingId, setMarkingId] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);
  const [streamRevision, setStreamRevision] = useState(0);
  const loadedRequest = useRef<string | null>(null);
  const activeRequest = useRef<AbortController | null>(null);
  const requestKey = `${unreadOnly}:${page}:${revision}`;

  const updateUnreadCount = useCallback((count: number) => {
    setUnreadCount(count);
    emitNotificationsChanged(count);
  }, []);

  function refresh(count?: number) {
    activeRequest.current?.abort();
    if (count !== undefined) updateUnreadCount(count);
    setRevision((current) => current + 1);
  }

  useLayoutEffect(() => {
    const controller = new AbortController();
    activeRequest.current = controller;
    const silent = loadedRequest.current === requestKey;
    if (!silent) loadedRequest.current = null;

    async function load() {
      if (controller.signal.aborted) return;
      if (!silent) setLoadError(null);
      try {
        const response = await listMyNotifications({
          unread_only: unreadOnly,
          page,
          page_size: 20,
          signal: controller.signal,
        });
        if (controller.signal.aborted) return;

        updateUnreadCount(response.unread_count);
        const lastPage = Math.max(1, response.meta.total_pages);
        if (page > lastPage) {
          selectPage(lastPage, true);
          return;
        }
        loadedRequest.current = requestKey;
        setResult({ requestKey, unreadOnly, response });
      } catch (err) {
        if (!controller.signal.aborted && !silent) {
          setLoadError({ requestKey, message: getFriendlyErrorMessage(err) });
        }
      }
    }

    void Promise.resolve().then(load);
    return () => controller.abort();
  }, [page, requestKey, selectPage, streamRevision, unreadOnly, updateUnreadCount]);

  const reloadFromStream = () => setStreamRevision((value) => value + 1);
  useEventStream({
    module: 'realtime.announcements',
    topics: ['me:notifications'],
    onEvent: reloadFromStream,
    onResync: reloadFromStream,
  });

  const handleMarkRead = async (item: UserNotificationView) => {
    if (item.read) return;
    setMarkingId(item.id);
    setMutationError(null);
    try {
      const res = await markNotificationRead(item.id);
      refresh(res.unread_count);
    } catch (err) {
      setMutationError(getFriendlyErrorMessage(err));
    } finally {
      setMarkingId(null);
    }
  };

  const handleMarkAllRead = async () => {
    setBusyAll(true);
    setMutationError(null);
    try {
      const res = await markAllNotificationsRead();
      refresh(res.unread_count);
    } catch (err) {
      setMutationError(getFriendlyErrorMessage(err));
    } finally {
      setBusyAll(false);
    }
  };

  const current = result?.requestKey === requestKey ? result.response : null;
  const error = loadError?.requestKey === requestKey ? loadError.message : null;
  const paginationMeta = result?.unreadOnly === unreadOnly ? result.response.meta : undefined;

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
              onClick={() => selectUnread(false)}
            >
              All
            </Toggle>
            <Toggle
              role="tab"
              variant="tab"
              selected={unreadOnly}
              aria-selected={unreadOnly}
              onClick={() => selectUnread(true)}
            >
              Unread ({unreadCount})
            </Toggle>
          </div>
          <Button asChild size="sm" variant="secondary">
            <Link to={ACCOUNT_PATHS.notifications + '#notifications'}>Email preferences</Link>
          </Button>
        </div>

        {mutationError ? (
          <Alert tone="destructive" title="Could not update notifications">{mutationError}</Alert>
        ) : null}

        {error ? (
          <Alert
            tone="destructive"
            title="Could not load notifications"
            action={
              <Button size="sm" variant="secondary" onClick={() => refresh()}>
                Try again
              </Button>
            }
          >
            {error}
          </Alert>
        ) : current?.data.length === 0 ? (
          <EmptyState
            title={unreadOnly ? 'No unread notifications' : 'No notifications yet'}
            description={
              unreadOnly
                ? 'Switch to All to see earlier notifications.'
                : 'Updates about your event registrations and speaker proposals appear here.'
            }
            action={unreadOnly ? (
              <Button type="button" variant="outline" size="sm" onClick={() => selectUnread(false)}>Show all notifications</Button>
            ) : (
              <Button asChild variant="outline" size="sm"><Link to="/events">Browse events</Link></Button>
            )}
          />
        ) : (
          <PaginatedList meta={paginationMeta} onPageChange={(nextPage) => {
            if (nextPage !== page) selectPage(nextPage);
          }}>
            {current ? (
              <ul role="list" aria-label="Notifications" className="ui-m-0 list-none rounded-md border border-solid border-border-hairline bg-surface-base p-0">
                {current.data.map((item) => {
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
            ) : <LoadingState label="Loading notifications..." />}
          </PaginatedList>
        )}
      </div>
    </AccountFrame>
  );
}

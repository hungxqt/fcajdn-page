import { useCallback, useEffect, useState } from 'react';
import { Webhook } from 'lucide-react';
import { Link } from 'react-router-dom';
import { useEventStream } from '../../../hooks/useEventStream';
import { chatopsProviderLabel, listChatopsEndpoints } from '../../../lib/chatopsApi';
import type { ChatopsEndpointView, EventView } from '../../../types/api';
import { Badge, Card } from '../../ui/Card';
import { StatusPill } from '../../ui/StatusPill';

/**
 * Compact ChatOps webhook summary displayed inside the Admin event "Email notifications" tab.
 * Visible to platform admins only.
 */
export function AdminEventChatopsCard({ event }: { event: EventView }) {
  const [endpoints, setEndpoints] = useState<ChatopsEndpointView[] | null>(null);

  const loadEndpoints = useCallback(
    (signal?: AbortSignal) => {
      listChatopsEndpoints({ event_id: event.id }, signal)
        .then((res) => {
          if (!signal?.aborted && Array.isArray(res?.endpoints)) {
            setEndpoints(res.endpoints);
          }
        })
        .catch(() => {
          // Non-blocking secondary summary card on event detail.
        });
    },
    [event.id],
  );

  useEffect(() => {
    const controller = new AbortController();
    loadEndpoints(controller.signal);
    return () => controller.abort();
  }, [loadEndpoints]);

  useEventStream({
    module: 'realtime.admin_dashboard',
    topics: ['admin:chatops'],
    onEvent: () => loadEndpoints(),
    onResync: () => loadEndpoints(),
  });

  const manageUrl = `/admin/chatops?event_id=${encodeURIComponent(event.id)}`;

  return (
    <Card>
      <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-4">
        <div className="ui-flex ui-flex-col gap-1">
          <div className="ui-flex ui-items-center ui-gap-2">
            <Webhook size={16} aria-hidden="true" className="text-text-muted" />
            <h2 className="ui-m-0 text-base font-semibold text-text-strong">
              Event ChatOps webhooks
            </h2>
          </div>
          <p className="ui-m-0 text-sm text-text-muted">
            Discord, Slack, and Telegram alerts scoped directly to {event.title} (zero-PII).
          </p>
        </div>
        <Link to={manageUrl} className="btn-link text-sm font-medium underline underline-offset-4">
          Manage ChatOps webhooks
        </Link>
      </div>

      {endpoints === null ? null : endpoints.length === 0 ? (
        <p className="ui-m-0 mt-4 text-sm text-text-muted">
          No event-specific ChatOps endpoints configured yet. Global endpoints still cover all
          events.
        </p>
      ) : (
        <ul className="ui-m-0 mt-4 ui-flex list-none ui-flex-col ui-gap-2 p-0">
          {endpoints.map((ep) => (
            <li
              key={ep.id}
              className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 rounded-md border border-solid border-border-hairline px-4 py-3"
            >
              <div className="ui-flex min-w-0 ui-flex-wrap ui-items-center ui-gap-2">
                <span className="font-medium text-text-strong">{ep.name}</span>
                <Badge tone="neutral">{chatopsProviderLabel(ep.provider)}</Badge>
                <code className="text-xs text-text-muted">{ep.secret_hint}</code>
              </div>
              <div className="ui-flex ui-items-center ui-gap-2">
                {ep.auto_disabled_reason ? (
                  <StatusPill tone="error">Auto-disabled</StatusPill>
                ) : ep.is_enabled ? (
                  <StatusPill tone="success">Active</StatusPill>
                ) : (
                  <StatusPill tone="neutral">Paused</StatusPill>
                )}
                <span className="text-xs text-text-muted tabular-nums">
                  {ep.enabled_triggers.length} trigger
                  {ep.enabled_triggers.length === 1 ? '' : 's'}
                </span>
              </div>
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}

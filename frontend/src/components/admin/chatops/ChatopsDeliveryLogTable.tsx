import { FilterX } from 'lucide-react';
import { Link } from 'react-router-dom';
import {
  CHATOPS_ALL_TRIGGERS,
  chatopsDeliveryStatusLabel,
  chatopsDeliveryStatusTone,
  chatopsProviderLabel,
  chatopsTriggerLabel,
} from '../../../lib/chatopsApi';
import { formatEventDateTime } from '../../../lib/format';
import type {
  AdminEventSummaryView,
  ChatopsDeliveryStatus,
  ChatopsDeliveryView,
  ChatopsEndpointView,
  ChatopsTriggerType,
  PageMeta,
} from '../../../types/api';
import { Alert } from '../../ui/Alert';
import { Button } from '../../ui/Button';
import { EmptyState, LoadingState } from '../../ui/Feedback';
import { NativeSelect } from '../../ui/NativeSelect';
import { PaginatedList } from '../../ui/PaginatedList';
import { StatusPill } from '../../ui/StatusPill';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '../../ui/shadcn/table';
import {
  AdminFilterBar,
  AdminFilterField,
  AdminMobileCard,
  AdminTableRegion,
} from '../AdminPage';
import { useAdminMobileLayout } from '../useAdminMobileLayout';

export interface ChatopsDeliveryFilters {
  endpoint_id: string;
  event_id: string;
  status: '' | ChatopsDeliveryStatus;
  trigger_type: '' | ChatopsTriggerType;
}

export interface ChatopsDeliveryLogTableProps {
  deliveries: ReadonlyArray<ChatopsDeliveryView>;
  meta?: PageMeta;
  loading: boolean;
  errorMsg: string | null;
  endpoints: ReadonlyArray<ChatopsEndpointView>;
  events: ReadonlyArray<AdminEventSummaryView>;
  filters: ChatopsDeliveryFilters;
  onFilterChange: (patch: Partial<ChatopsDeliveryFilters>) => void;
  onClearFilters: () => void;
  onPageChange: (nextPage: number) => void;
}

function formatOutcome(row: ChatopsDeliveryView): string {
  const parts: string[] = [];
  if (row.http_status !== null) {
    parts.push(`HTTP ${row.http_status}`);
  }
  if (row.error_code) {
    parts.push(row.error_code);
  }
  if (row.error_summary) {
    parts.push(row.error_summary);
  }
  if (parts.length === 0) {
    return row.status === 'sent' ? 'Delivered' : 'Scheduled';
  }
  return parts.join(' — ');
}

export function ChatopsDeliveryLogTable({
  deliveries,
  meta,
  loading,
  errorMsg,
  endpoints,
  events,
  filters,
  onFilterChange,
  onClearFilters,
  onPageChange,
}: ChatopsDeliveryLogTableProps) {
  const mobile = useAdminMobileLayout();
  const hasActiveFilters = Boolean(
    filters.endpoint_id || filters.event_id || filters.status || filters.trigger_type,
  );

  return (
    <div className="ui-flex ui-flex-col ui-gap-4">
      <AdminFilterBar>
        <AdminFilterField label="Endpoint" htmlFor="chatops-delivery-endpoint">
          <NativeSelect
            id="chatops-delivery-endpoint"
            value={filters.endpoint_id}
            onChange={(e) => onFilterChange({ endpoint_id: e.target.value })}
          >
            <option value="">All endpoints</option>
            {endpoints.map((ep) => (
              <option key={ep.id} value={ep.id}>
                {ep.name} ({chatopsProviderLabel(ep.provider)})
              </option>
            ))}
          </NativeSelect>
        </AdminFilterField>

        <AdminFilterField label="Event scope" htmlFor="chatops-delivery-event">
          <NativeSelect
            id="chatops-delivery-event"
            value={filters.event_id}
            onChange={(e) => onFilterChange({ event_id: e.target.value })}
          >
            <option value="">All scopes</option>
            {events.map((ev) => (
              <option key={ev.id} value={ev.id}>
                {ev.title}
              </option>
            ))}
          </NativeSelect>
        </AdminFilterField>

        <AdminFilterField label="Status" htmlFor="chatops-delivery-status">
          <NativeSelect
            id="chatops-delivery-status"
            value={filters.status}
            onChange={(e) =>
              onFilterChange({ status: e.target.value as ChatopsDeliveryFilters['status'] })
            }
          >
            <option value="">All statuses</option>
            <option value="sent">Sent</option>
            <option value="pending">Pending retry</option>
            <option value="delivering">Delivering</option>
            <option value="failed">Failed</option>
          </NativeSelect>
        </AdminFilterField>

        <AdminFilterField label="Trigger" htmlFor="chatops-delivery-trigger">
          <NativeSelect
            id="chatops-delivery-trigger"
            value={filters.trigger_type}
            onChange={(e) =>
              onFilterChange({
                trigger_type: e.target.value as ChatopsDeliveryFilters['trigger_type'],
              })
            }
          >
            <option value="">All triggers</option>
            {CHATOPS_ALL_TRIGGERS.map((trigger) => (
              <option key={trigger.value} value={trigger.value}>
                {trigger.label}
              </option>
            ))}
          </NativeSelect>
        </AdminFilterField>
        {hasActiveFilters ? (
          <div className="ui-flex ui-items-end">
            <Button type="button" variant="outline" size="sm" onClick={onClearFilters}>
              <FilterX size={14} aria-hidden="true" />
              Clear filters
            </Button>
          </div>
        ) : null}
      </AdminFilterBar>

      {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

      {loading ? (
        <LoadingState label="Loading ChatOps deliveries…" />
      ) : deliveries.length === 0 ? (
        <EmptyState
          title="No ChatOps deliveries recorded"
          description={
            hasActiveFilters
              ? 'No delivery attempts match the active filters.'
              : 'Send a test ping from an endpoint or wait for a live operational trigger.'
          }
          action={
            hasActiveFilters ? (
              <Button type="button" variant="outline" size="sm" onClick={onClearFilters}>
                Clear filters
              </Button>
            ) : undefined
          }
        />
      ) : (
        <PaginatedList meta={meta} onPageChange={onPageChange}>
          {mobile ? (
            <div className="ui-flex ui-flex-col ui-gap-4">
              {deliveries.map((row) => (
                <AdminMobileCard
                  key={row.id}
                  title={row.endpoint_name}
                  subtitle={`${chatopsProviderLabel(row.provider)} · ${chatopsTriggerLabel(row.trigger_type)}`}
                  status={
                    <StatusPill tone={chatopsDeliveryStatusTone(row.status)}>
                      {chatopsDeliveryStatusLabel(row.status)}
                    </StatusPill>
                  }
                  summary={
                    <span>
                      Attempts: {row.attempt_count} / {row.max_attempts} ·{' '}
                      {formatEventDateTime(row.sent_at ?? row.created_at)}
                    </span>
                  }
                  details={
                    <div className="ui-flex ui-flex-col ui-gap-2">
                      <div>
                        Scope:{' '}
                        {row.event_id && row.event_title ? (
                          <Link
                            to={`/admin/events/${encodeURIComponent(row.event_id)}`}
                            className="underline underline-offset-4"
                          >
                            {row.event_title}
                          </Link>
                        ) : (
                          'Global (all events)'
                        )}
                      </div>
                      <div className="wrap-anywhere">Outcome: {formatOutcome(row)}</div>
                    </div>
                  }
                />
              ))}
            </div>
          ) : (
            <AdminTableRegion label="ChatOps delivery history">
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead scope="col">Timestamp</TableHead>
                    <TableHead scope="col">Endpoint</TableHead>
                    <TableHead scope="col">Trigger</TableHead>
                    <TableHead scope="col">Scope</TableHead>
                    <TableHead scope="col">Status</TableHead>
                    <TableHead scope="col">Attempts</TableHead>
                    <TableHead scope="col">Outcome</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {deliveries.map((row) => (
                    <TableRow key={row.id}>
                      <TableCell className="whitespace-nowrap font-mono text-xs text-text-muted tabular-nums">
                        {formatEventDateTime(row.sent_at ?? row.created_at)}
                      </TableCell>
                      <TableCell>
                        <div className="font-medium text-text-strong">{row.endpoint_name}</div>
                        <div className="text-xs text-text-muted">
                          {chatopsProviderLabel(row.provider)}
                        </div>
                      </TableCell>
                      <TableCell className="text-sm">
                        {chatopsTriggerLabel(row.trigger_type)}
                      </TableCell>
                      <TableCell className="text-sm">
                        {row.event_id && row.event_title ? (
                          <Link
                            to={`/admin/events/${encodeURIComponent(row.event_id)}`}
                            className="wrap-anywhere underline underline-offset-4"
                          >
                            {row.event_title}
                          </Link>
                        ) : (
                          <span className="text-text-muted">Global</span>
                        )}
                      </TableCell>
                      <TableCell>
                        <StatusPill tone={chatopsDeliveryStatusTone(row.status)}>
                          {chatopsDeliveryStatusLabel(row.status)}
                        </StatusPill>
                      </TableCell>
                      <TableCell className="whitespace-nowrap tabular-nums">
                        {row.attempt_count} / {row.max_attempts}
                      </TableCell>
                      <TableCell className="max-w-xs wrap-anywhere text-xs text-text-muted">
                        {formatOutcome(row)}
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </AdminTableRegion>
          )}
        </PaginatedList>
      )}
    </div>
  );
}

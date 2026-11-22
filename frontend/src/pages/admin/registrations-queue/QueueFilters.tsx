import { AlertTriangle, Clock, Search, X } from 'lucide-react';
import { Button } from '../../../components/ui/Button';
import { Card } from '../../../components/ui/Card';
import { Input } from '../../../components/ui/Input';
import { NativeSelect } from '../../../components/ui/NativeSelect';
import type { RegistrationStatus } from '../../../types/api';
import type { AdminRegistrationsQueueModel } from './useAdminRegistrationsQueue';

export function QueueFilters({ model }: { model: AdminRegistrationsQueueModel }) {
  const {
    eventIdParam,
    status,
    lifecycle,
    queueCategory,
    stalledOnly,
    staleFilterActive,
    staleHoursValid,
    stalePendingCount,
    sort,
    searchInput,
    setSearchInput,
    clearSelection,
    result,
    updateParam,
    filteredEventTitle,
  } = model;

  return (
    <Card compact>
      <div className="grid grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-4">
        <label className="ui-flex ui-flex-col ui-gap-2 xl:col-span-2">
          <span className="text-sm font-medium text-text-strong">
            Search by applicant name, email, or event
          </span>
          <span className="relative">
            <Search
              className="pointer-events-none absolute left-4 top-1/2 size-ext-16 -translate-y-1/2 text-text-muted"
              aria-hidden="true"
            />
            <Input
              type="search"
              className="min-h-control-lg pl-10"
              maxLength={100}
              autoCorrect="off"
              autoCapitalize="none"
              spellCheck={false}
              placeholder="Name, email, or event"
              value={searchInput}
              onChange={(event) => {
                clearSelection();
                setSearchInput(event.target.value);
              }}
            />
          </span>
        </label>
        <label className="ui-flex ui-flex-col ui-gap-2">
          <span className="text-sm font-medium text-text-strong">Status</span>
          <NativeSelect
            className="min-h-control-lg"
            value={status}
            onChange={(event) => {
              const nextStatus = event.target.value as RegistrationStatus;
              updateParam({
                status: nextStatus,
                sort: nextStatus === 'pending' ? 'priority' : 'applied_at',
                ...(nextStatus !== 'pending' ? { stale_hours: null } : {}),
              });
            }}
          >
            <option value="waitlisted">Waitlisted</option>
            <option value="pending">Pending review</option>
            <option value="registered">Approved</option>
            <option value="rejected">Rejected</option>
            <option value="cancelled">Canceled</option>
          </NativeSelect>
        </label>
        <label className="ui-flex ui-flex-col ui-gap-2">
          <span className="text-sm font-medium text-text-strong">Timing</span>
          <NativeSelect
            className="min-h-control-lg"
            value={lifecycle}
            onChange={(event) =>
              updateParam({ lifecycle: event.target.value === 'all' ? null : event.target.value })
            }
          >
            <option value="all">All time</option>
            <option value="active">Active</option>
            <option value="expired">Expired / Closed</option>
          </NativeSelect>
        </label>
        <label className="ui-flex ui-flex-col ui-gap-2">
          <span className="text-sm font-medium text-text-strong">Filter by queue source</span>
          <NativeSelect
            className="min-h-control-lg"
            value={queueCategory}
            onChange={(event) =>
              updateParam({
                queue_category: event.target.value === 'all' ? null : event.target.value,
              })
            }
          >
            <option value="all">All sources</option>
            <option value="direct_pending">Direct application</option>
            <option value="promoted_waitlist">Promoted from waitlist</option>
            <option value="targeted_extra">Targeted extra slot</option>
          </NativeSelect>
        </label>
        <label className="ui-flex ui-flex-col ui-gap-2">
          <span className="text-sm font-medium text-text-strong">Sort by</span>
          <NativeSelect
            className="min-h-control-lg"
            value={sort}
            onChange={(event) => updateParam({ sort: event.target.value })}
          >
            <option value="priority">FIFO priority order</option>
            <option value="applied_at">Oldest submitted first</option>
            <option value="-applied_at">Newest submitted first</option>
            <option value="pending_since">Longest pending first</option>
            <option value="-pending_since">Newest pending first</option>
          </NativeSelect>
        </label>
        <div className="ui-flex ui-flex-wrap ui-items-end ui-gap-2 xl:col-span-2">
          <Button
            size="lg"
            variant={stalledOnly ? 'primary' : 'outline'}
            aria-pressed={stalledOnly}
            onClick={() => updateParam({ stalled: stalledOnly ? null : 'true' })}
          >
            <AlertTriangle className="size-ext-16" aria-hidden="true" /> Expired applications only
          </Button>
          <Button
            size="lg"
            variant={staleFilterActive && staleHoursValid === 48 ? 'primary' : 'outline'}
            aria-pressed={staleFilterActive && staleHoursValid === 48}
            onClick={() => {
              if (staleFilterActive && staleHoursValid === 48) {
                updateParam({ stale_hours: null });
              } else {
                updateParam({ status: 'pending', stale_hours: '48' });
              }
            }}
          >
            <Clock className="size-ext-16" aria-hidden="true" /> Pending &gt; 48h
            {stalePendingCount > 0 ? ` (${stalePendingCount})` : ''}
          </Button>
          {eventIdParam ? (
            <Button size="lg" variant="outline" onClick={() => updateParam({ event_id: null })}>
              <X className="size-ext-16" aria-hidden="true" /> Clear filter:{' '}
              {filteredEventTitle || 'event'}
            </Button>
          ) : null}
          <span className="ml-auto self-center font-mono text-sm text-text-muted tabular-nums">
            {result ? `${result.meta.total_items} applications` : ''}
          </span>
        </div>
      </div>
    </Card>
  );
}
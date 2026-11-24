import { Clock, Search, X } from 'lucide-react';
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
    staleFilterActive,
    staleHoursValid,
    stalePendingCount,
    sort,
    occupation,
    experienceBand,
    hasLinks,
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
                sort: 'applied_at',
                ...(nextStatus !== 'pending' ? { stale_hours: null } : {}),
              });
            }}
          >
            <option value="pending">Pending review</option>
            <option value="registered">Approved</option>
            <option value="rejected">Rejected</option>
            <option value="revoked">Revoked</option>
            <option value="cancelled">Canceled</option>
          </NativeSelect>
        </label>
        <label className="ui-flex ui-flex-col ui-gap-2">
          <span className="text-sm font-medium text-text-strong">Sort by</span>
          <NativeSelect
            className="min-h-control-lg"
            value={sort}
            onChange={(event) => updateParam({ sort: event.target.value })}
          >
            <option value="applied_at">Oldest submitted first</option>
            <option value="-applied_at">Newest submitted first</option>
            <option value="links_first">Profile links first</option>
          </NativeSelect>
        </label>
        <label className="ui-flex ui-flex-col ui-gap-2">
          <span className="text-sm font-medium text-text-strong">Occupation</span>
          <NativeSelect
            className="min-h-control-lg"
            value={occupation}
            onChange={(event) => updateParam({ occupation_status: event.target.value || null })}
          >
            <option value="">Any occupation</option>
            <option value="student">Student</option>
            <option value="working">Working</option>
          </NativeSelect>
        </label>
        <label className="ui-flex ui-flex-col ui-gap-2">
          <span className="text-sm font-medium text-text-strong">Cloud experience</span>
          <NativeSelect
            className="min-h-control-lg"
            value={experienceBand}
            onChange={(event) => updateParam({ cloud_experience_band: event.target.value || null })}
          >
            <option value="">Any experience</option>
            <option value="lt_1">Less than 1 year</option>
            <option value="1_3">1–3 years</option>
            <option value="3_5">3–5 years</option>
            <option value="gt_5">More than 5 years</option>
          </NativeSelect>
        </label>
        <label className="ui-flex ui-flex-col ui-gap-2">
          <span className="text-sm font-medium text-text-strong">Profile links</span>
          <NativeSelect
            className="min-h-control-lg"
            value={hasLinks}
            onChange={(event) => updateParam({ has_links: event.target.value || null })}
          >
            <option value="">Any</option>
            <option value="true">Has links</option>
            <option value="false">No links</option>
          </NativeSelect>
        </label>
        <div className="ui-flex ui-flex-wrap ui-items-end ui-gap-2 xl:col-span-4">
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
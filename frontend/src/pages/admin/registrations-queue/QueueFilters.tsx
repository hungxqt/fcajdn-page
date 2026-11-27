import { ChevronDown, Clock, Search } from 'lucide-react';
import { useId, useState } from 'react';
import { Button } from '../../../components/ui/Button';
import { Card } from '../../../components/ui/Card';
import { Input } from '../../../components/ui/Input';
import { NativeSelect } from '../../../components/ui/NativeSelect';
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
    updateParam,
    eventOptions,
    eventOptionsFailed,
    selectedEvent,
  } = model;
  const advancedId = useId();
  const [advancedOpen, setAdvancedOpen] = useState(false);
  const activeFilters = [occupation, experienceBand, hasLinks].filter(Boolean).length;
  const showAdvanced = advancedOpen || activeFilters > 0;
  const extraOption = eventIdParam && !eventOptions.some((event) => event.id === eventIdParam);

  return (
    <Card compact className="p-3">
      <div className="grid grid-cols-2 gap-x-3 gap-y-2 lg:grid-cols-4">
        <label className="ui-flex min-w-0 ui-flex-col gap-1">
          <span className="text-sm font-medium text-text-strong">
            Search
          </span>
          <span className="relative">
            <Search
              className="pointer-events-none absolute left-4 top-1/2 size-ext-16 -translate-y-1/2 text-text-muted"
              aria-hidden="true"
            />
            <Input
              type="search"
              aria-label="Search by applicant name, email, or event"
              className="min-h-11 pl-10"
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
        <label className="ui-flex min-w-0 ui-flex-col gap-1">
          <span className="text-sm font-medium text-text-strong">Status</span>
          <NativeSelect
            className="min-h-11 min-w-0 truncate px-2"
            value={status}
            onChange={(event) => {
              const nextStatus = event.target.value;
              updateParam({
                status: nextStatus,
                sort: 'applied_at',
                ...(nextStatus !== 'pending' ? { stale_hours: null } : {}),
              });
            }}
          >
            <option value="pending">Pending review</option>
            <option value="all">All statuses</option>
            <option value="registered">Approved</option>
            <option value="rejected">Rejected</option>
            <option value="revoked">Revoked</option>
            <option value="cancelled">Canceled</option>
          </NativeSelect>
        </label>
        <label className="ui-flex min-w-0 ui-flex-col gap-1">
          <span className="text-sm font-medium text-text-strong">Sort by</span>
          <NativeSelect
            className="min-h-11 min-w-0 truncate px-2"
            value={sort}
            onChange={(event) => updateParam({ sort: event.target.value })}
          >
            <option value="applied_at">Oldest first</option>
            <option value="-applied_at">Newest first</option>
            <option value="links_first">Profile links first</option>
          </NativeSelect>
        </label>
        <label className="ui-flex min-w-0 ui-flex-col gap-1">
          <span className="text-sm font-medium text-text-strong">Event</span>
          <NativeSelect
            className="min-h-11 min-w-0 truncate px-2"
            value={eventIdParam}
            onChange={(event) => updateParam({ event_id: event.target.value || null })}
          >
            <option value="">All events</option>
            {extraOption ? <option value={eventIdParam}>{selectedEvent?.title ?? 'Selected event'}</option> : null}
            {eventOptions.map((event) => <option key={event.id} value={event.id}>{event.title}</option>)}
          </NativeSelect>
        </label>
      </div>
      {eventOptionsFailed ? <p className="mt-2 text-xs text-text-muted">Some events could not be loaded.</p> : null}
      <div className="mt-1 ui-flex ui-flex-wrap ui-items-center ui-gap-2">
        <Button
          size="sm"
          variant="secondary"
          className="min-h-11 px-3"
          aria-controls={advancedId}
          aria-expanded={showAdvanced}
          aria-disabled={activeFilters > 0 || undefined}
          onClick={() => { if (!activeFilters) setAdvancedOpen(!advancedOpen); }}
        >
          <ChevronDown className={showAdvanced ? 'size-4 rotate-180' : 'size-4'} aria-hidden="true" />
          More filters{activeFilters > 0 ? ` (${activeFilters})` : ''}
        </Button>
        <Button
          size="sm"
          className="min-h-11 px-3"
          variant={staleFilterActive && staleHoursValid === 48 ? 'primary' : 'outline'}
          aria-pressed={staleFilterActive && staleHoursValid === 48}
          onClick={() => updateParam(staleFilterActive && staleHoursValid === 48
            ? { stale_hours: null }
            : { status: 'pending', stale_hours: '48' })}
        >
          <Clock className="size-ext-16" aria-hidden="true" /> Pending &gt; 48h
          {stalePendingCount > 0 ? ` (${stalePendingCount})` : ''}
        </Button>
      </div>
      <div id={advancedId} hidden={!showAdvanced}>
        <div className="mt-2 grid grid-cols-2 gap-3 lg:grid-cols-3">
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
        </div>
      </div>
    </Card>
  );
}

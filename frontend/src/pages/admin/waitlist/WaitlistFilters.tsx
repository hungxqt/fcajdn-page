import { Button } from '../../../components/ui/Button';
import { Badge, Card } from '../../../components/ui/Card';
import { SelectField, TextInput } from '../../../components/ui/FormFields';
import { PROMOTION_NOTICE } from '../../../lib/format';
import type { WaitlistController } from './useWaitlistPage';

export function WaitlistFilters({ controller: c }: { controller: WaitlistController; }) {
  const {
    eventId, lifecycle, sourceType, applicantStatus, searchDraft, setSearchDraft, sort, setParam,
    filteredEventSample, filteredEventExpired, batchCount, setBatchCount, promoteNext, busyId,
    filteredEventLockedExplain,
  } = c;
  return (
    <>
      <div>
        <h1 className="page-title">Waitlist</h1>
        <p className="page-subtitle">
          FIFO order by the time of joining the waitlist. {PROMOTION_NOTICE}
        </p>
      </div>

      <Card>
        <form
          className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3 [&_[data-slot=input]]:min-h-control-lg [&_[data-slot=native-select]]:min-h-control-lg"
          onSubmit={(e) => {
            e.preventDefault();
            setParam('q', searchDraft.trim());
          }}
        >
          <TextInput
            id="waitlist-event"
            label="Event ID (event_id)"
            value={eventId}
            onChange={(e) => setParam('event_id', e.target.value.trim())}
            placeholder="Event UUID"
          />
          <SelectField
            id="waitlist-lifecycle"
            label="Event lifecycle"
            value={lifecycle}
            onChange={(e) =>
              setParam('lifecycle', e.target.value === 'all' ? '' : e.target.value)
            }
          >
            <option value="all">All</option>
            <option value="active">Active</option>
            <option value="expired">Expired / Closed</option>
          </SelectField>
          <SelectField
            id="waitlist-source"
            label="Source"
            value={sourceType}
            onChange={(e) => setParam('source_type', e.target.value)}
          >
            <option value="">All</option>
            <option value="direct">Direct application</option>
            <option value="speaker_fallback">Fallback from speaker proposal</option>
          </SelectField>
          <SelectField
            id="waitlist-applicant-status"
            label="Account"
            value={applicantStatus}
            onChange={(e) => setParam('applicant_status', e.target.value)}
          >
            <option value="">All</option>
            <option value="active">Active</option>
            <option value="suspended">Suspended</option>
            <option value="deactivated">Deactivated</option>
          </SelectField>
          <TextInput
            id="waitlist-q"
            label="Search by name, email, or event"
            type="search"
            autoCorrect="off"
            autoCapitalize="none"
            spellCheck={false}
            placeholder="Search by name, email, or event..."
            value={searchDraft}
            maxLength={100}
            onChange={(e) => setSearchDraft(e.target.value)}
          />
          <SelectField
            id="waitlist-sort"
            label="Sort by"
            value={sort}
            onChange={(e) => setParam('sort', e.target.value)}
          >
            <option value="waitlisted_at">Joined earliest first (FIFO)</option>
            <option value="-waitlisted_at">Joined latest first</option>
          </SelectField>
          <div className="ui-flex ui-items-end">
            <Button type="submit" size="lg" variant="secondary">
              Filter
            </Button>
          </div>
        </form>

        {eventId ? (
          <div className="mt-4 flex flex-col gap-2">
            {filteredEventSample ? (
              <div className="text-xs text-muted pill-balance-row tabular-nums">
                <span>
                  Event: <strong>{filteredEventSample.event_title}</strong>
                </span>
                <span>
                  · General seats: {filteredEventSample.event_registered_count}/
                  {filteredEventSample.event_capacity} ({filteredEventSample.seats_remaining}{' '}
                  seats left)
                </span>
                {filteredEventSample.open_general_review_slots !== undefined ? (
                  <span>
                    · Open general review slots:{' '}
                    <strong>{filteredEventSample.open_general_review_slots}</strong>
                  </span>
                ) : null}
                {(filteredEventSample.allocated_extra_count ?? 0) > 0 ? (
                  <Badge tone="outline">
                    {filteredEventSample.allocated_extra_count} extra slots open
                  </Badge>
                ) : null}
                {!filteredEventExpired && (filteredEventSample.stalled_pending_count ?? 0) > 0 ? (
                  <Badge tone="destructive">
                    {filteredEventSample.stalled_pending_count} overdue applications pending review
                  </Badge>
                ) : null}
              </div>
            ) : null}
            <form className="flex items-end gap-2 flex-wrap" onSubmit={promoteNext}>
              <TextInput
                id="waitlist-batch-count"
                label="Move first N applicants to pending review"
                type="number"
                min={1}
                max={50}
                disabled={filteredEventExpired}
                value={batchCount}
                onChange={(e) => setBatchCount(e.target.value)}
              />
              <Button
                type="submit"
                loading={busyId === 'batch'}
                disabled={busyId !== null || filteredEventExpired}
              >
                Move in FIFO order
              </Button>
            </form>
            {filteredEventLockedExplain ? (
              <p className="text-xs text-subtle m-0">{filteredEventLockedExplain}</p>
            ) : null}
          </div>
        ) : (
          <p className="text-xs text-subtle mt-3 mb-0">
            Select an event (event_id) to move applicants in bulk in FIFO order. You can also tick applicants from the same event
            below to allocate targeted extra slots.
          </p>
        )}
      </Card>
    </>
  );
}

import { useCallback, useRef, useState } from 'react';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { Input } from '../../../components/ui/Input';
import { Modal } from '../../../components/ui/Modal';
import { Pagination } from '../../../components/ui/Pagination';
import { apiFetch } from '../../../lib/api';
import { formatEventDateTime } from '../../../lib/format';
import { foldVietnameseSearch, hasMinSearchTermLength } from '../../../lib/search';
import type { AdminEventSummaryView, ListResponse } from '../../../types/api';
import { useComparisonQuery } from './useComparisonQuery';

export type EventOption = Pick<AdminEventSummaryView, 'id' | 'title' | 'starts_at'>;

type Selection = {
  excludedId?: string;
  onSelect: (event: EventOption) => void;
};

// The admin list accepts one status per request. Keep the two groups
// independently paginated so older events remain reachable.
function EventOptions({ status, search, excludedId, onSelect }: Selection & {
  status: 'published' | 'completed';
  search: string;
}) {
  const [page, setPage] = useState(1);
  const load = useCallback((signal: AbortSignal) => (
    apiFetch<ListResponse<AdminEventSummaryView>>('/api/v1/admin/events', {
      signal,
      query: { status, q: search || undefined, page, page_size: 4, sort: '-starts_at' },
    })
  ), [page, search, status]);
  const { data, error, refresh, loading } = useComparisonQuery(load, search && page === 1 ? 250 : 0);
  const term = foldVietnameseSearch(search);
  const label = status === 'published' ? 'Published' : 'Completed';

  return (
    <section aria-label={label} className="ui-flex-col min-h-[calc(var(--spacing-ext-64)+var(--spacing-ext-32))] min-w-0 ui-gap-2">
      <h3 className="ui-m-0 ui-text-sm ui-font-semibold">{label}</h3>
      {loading && <span role="status">Loading events…</span>}
      {error && (
        <Alert tone="destructive" action={<Button variant="outline" onClick={refresh}>Retry</Button>}>
          {error}
        </Alert>
      )}
      {data?.data.length === 0 && <span className="text-text-muted">No {status} events found.</span>}
      {data?.data.map((event) => {
        const venue = event.location?.venue_name;
        const showVenue = term && venue && !foldVietnameseSearch(event.title).includes(term)
          && foldVietnameseSearch(venue).includes(term);
        return (
          <Button
            key={event.id}
            variant="outline"
            className="h-auto! min-h-control-lg flex-col items-start rounded-md px-4 py-3 text-left"
            disabled={event.id === excludedId}
            onClick={() => onSelect(event)}
          >
            <span className="max-w-full wrap-anywhere">{event.title}</span>
            <span className="max-w-full wrap-anywhere font-mono text-text-muted">
              {formatEventDateTime(event.starts_at)}{event.id === excludedId && ' · Already selected'}
            </span>
            {showVenue && <span className="max-w-full wrap-anywhere text-text-muted">{venue}</span>}
          </Button>
        );
      })}
      {data && <Pagination buttonSize="lg" meta={data.meta} onPageChange={setPage} />}
    </section>
  );
}

export function EventPicker({ title, onClose, ...selection }: Selection & {
  title: string;
  onClose: () => void;
}) {
  const searchRef = useRef<HTMLInputElement>(null);
  const [input, setInput] = useState('');
  const search = input.trim();
  return (
    <Modal open title={title} onClose={onClose} initialFocusRef={searchRef} size="lg">
      <div className="ui-flex-col ui-gap-5">
        <label className="ui-flex-col ui-gap-2">
          Search events
          <Input ref={searchRef} type="search" maxLength={100} value={input}
            onChange={(event) => setInput(event.target.value)} />
        </label>
        {search && !hasMinSearchTermLength(search) ? (
          <span role="status">Enter at least two characters to search.</span>
        ) : (
          <div key={search} className="grid min-w-0 grid-cols-1 ui-gap-6 md:grid-cols-2">
            <EventOptions status="published" search={search} {...selection} />
            <EventOptions status="completed" search={search} {...selection} />
          </div>
        )}
      </div>
    </Modal>
  );
}

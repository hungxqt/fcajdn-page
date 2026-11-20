import { lazy, Suspense, useEffect, useMemo, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { CalendarDays, List, RotateCcw, Search } from 'lucide-react';
import { apiFetch } from '@/lib/api';
import type { EventSummaryView, ListResponse } from '@/types/api';
import { Input } from '@/components/ui/Input';
import { Button } from '@/components/ui/Button';
import { DateGroupedEventList } from '@/components/events/DateGroupedEventList';
import { QuickFilterBar, type QuickFilter } from '@/components/events/QuickFilterBar';

const EventsCalendar = lazy(() =>
  import('@/components/events/EventsCalendar').then((module) => ({ default: module.EventsCalendar })),
);

type DiscoveryTab = 'upcoming' | 'cfp' | 'past';
type DiscoveryView = 'list' | 'calendar';

const tabs: Array<{ value: DiscoveryTab; label: string }> = [
  { value: 'upcoming', label: 'Sắp diễn ra' },
  { value: 'cfp', label: 'Mở CFP' },
  { value: 'past', label: 'Đã diễn ra' },
];

function isTab(value: string | null): value is DiscoveryTab {
  return value === 'upcoming' || value === 'cfp' || value === 'past';
}

function monthNow(): string {
  const now = new Date();
  return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}`;
}

function ListSkeleton() {
  return (
    <div role="status" aria-label="Đang tải danh sách sự kiện" className="flex animate-pulse flex-col gap-3 motion-reduce:animate-none">
      {[0, 1, 2].map((item) => <div key={item} className="h-ext-64 rounded-md bg-surface-muted md:h-8" />)}
      <span className="sr-only">Đang tải danh sách sự kiện…</span>
    </div>
  );
}

export function EventsDiscoveryPage() {
  const [searchParams, setSearchParams] = useSearchParams();
  const tab: DiscoveryTab = isTab(searchParams.get('tab')) ? searchParams.get('tab') as DiscoveryTab : 'upcoming';
  const view: DiscoveryView = searchParams.get('view') === 'calendar' ? 'calendar' : 'list';
  const month = searchParams.get('month') || monthNow();
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);

  const [events, setEvents] = useState<EventSummaryView[]>([]);
  const [meta, setMeta] = useState<ListResponse<EventSummaryView>['meta'] | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState(false);
  const [retry, setRetry] = useState(0);
  const [search, setSearch] = useState('');
  const [filters, setFilters] = useState<QuickFilter[]>([]);

  useEffect(() => {
    if (view === 'calendar') return;
    const controller = new AbortController();
    Promise.resolve()
      .then(() => {
        if (controller.signal.aborted) return null;
        setLoading(true);
        setError(false);
        return apiFetch<ListResponse<EventSummaryView>>('/api/v1/events', {
          query: {
            status: tab === 'past' ? 'completed' : 'published',
            page,
            page_size: 100,
            sort: tab === 'past' ? '-starts_at' : 'starts_at',
          },
          signal: controller.signal,
        });
      })
      .then((response) => {
        if (!response || controller.signal.aborted) return;
        setEvents((current) => page === 1 ? response.data : [...current, ...response.data]);
        setMeta(response.meta);
      })
      .catch((reason: unknown) => {
        if (!(reason instanceof DOMException && reason.name === 'AbortError')) setError(true);
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [page, retry, tab, view]);

  const visibleEvents = useMemo(() => {
    const query = search.trim().toLocaleLowerCase('vi-VN');
    return events.filter((event) => {
      if (tab === 'cfp' && !event.speaker_application_window.is_open) return false;
      if (filters.some((filter) => filter !== 'available' && event.location.type !== filter)) return false;
      if (filters.includes('available') && event.seats_remaining <= 0) return false;
      if (!query) return true;
      const searchable = [event.title, event.location.venue_name, event.location.venue_address]
        .filter(Boolean)
        .join(' ')
        .toLocaleLowerCase('vi-VN');
      return searchable.includes(query);
    });
  }, [events, filters, search, tab]);

  const updateParams = (updates: Record<string, string | null>) => {
    const next = new URLSearchParams(searchParams);
    Object.entries(updates).forEach(([key, value]) => value ? next.set(key, value) : next.delete(key));
    setSearchParams(next);
  };

  const changeTab = (nextTab: DiscoveryTab) => {
    setEvents([]);
    setMeta(null);
    setFilters([]);
    setSearch('');
    updateParams({ tab: nextTab === 'upcoming' ? null : nextTab, page: null });
  };

  const clearFilters = () => {
    setSearch('');
    setFilters([]);
  };

  const toggleFilter = (filter: QuickFilter) => {
    setFilters((current) => {
      if (filter === 'available') {
        return current.includes(filter) ? current.filter((item) => item !== filter) : [...current, filter];
      }
      const withoutLocation = current.filter((item) => item === 'available');
      return current.includes(filter) ? withoutLocation : [...withoutLocation, filter];
    });
  };

  const hasFilters = search.trim().length > 0 || filters.length > 0;
  const status = tab === 'past' ? 'completed' : 'published';

  return (
    <main className="grid min-w-0 grid-cols-4 gap-4 md:grid-cols-8 lg:grid-cols-12">
      <div className="col-span-4 min-w-0 md:col-span-8 lg:col-span-12">
        <header className="border-0 border-b border-solid border-border-hairline pb-7 md:pb-8">
          <p className="m-0 font-mono text-xs font-medium uppercase tracking-heading text-text-muted">Lịch cộng đồng</p>
          <h1 className="mt-3 mb-0 text-balance text-2xl font-semibold leading-(--typography-heading-lg-line-height) tracking-(--typography-heading-lg-letter-spacing) text-text-strong sm:text-5xl sm:leading-(--typography-display-lg-line-height) sm:tracking-(--typography-display-lg-letter-spacing)">
            Khám phá sự kiện
          </h1>
          <p className="mt-4 mb-0 text-base leading-body-md text-text-muted text-pretty">
            Tìm ngày phù hợp, xem hình thức tổ chức và mở thông tin chi tiết trong một lịch duy nhất.
          </p>
        </header>

        <div className="mt-7 flex min-w-0 flex-col gap-4 md:mt-8">
          <div className="grid min-w-0 grid-cols-1 gap-3 lg:grid-cols-2 lg:items-center">
            <div className="flex min-w-0 overflow-x-auto pb-1" role="group" aria-label="Nhóm sự kiện">
              {tabs.map((item) => (
                <Button
                  key={item.value}
                  variant={tab === item.value ? 'primary' : 'secondary'}
                  aria-pressed={tab === item.value}
                  onClick={() => changeTab(item.value)}
                  className="shrink-0"
                >
                  {item.label}
                </Button>
              ))}
            </div>
            <div className="flex shrink-0 lg:justify-self-end" role="group" aria-label="Chế độ xem">
              <Button variant={view === 'list' ? 'primary' : 'secondary'} aria-pressed={view === 'list'} onClick={() => updateParams({ view: null })}>
                <List className="size-ext-16" aria-hidden="true" /> Danh sách
              </Button>
              <Button variant={view === 'calendar' ? 'primary' : 'secondary'} aria-pressed={view === 'calendar'} onClick={() => updateParams({ view: 'calendar' })}>
                <CalendarDays className="size-ext-16" aria-hidden="true" /> Lịch
              </Button>
            </div>
          </div>

          <div className="grid min-w-0 grid-cols-4 gap-3 md:grid-cols-8">
            <label className="col-span-4 min-w-0 md:col-span-8 lg:col-span-5">
              <span className="sr-only">Tìm sự kiện</span>
              <span className="flex min-w-0 items-center gap-3">
                <span className="inline-flex size-ext-48 shrink-0 items-center justify-center rounded-md border border-solid border-border-default bg-surface-base text-text-muted shadow-ring" aria-hidden="true">
                  <Search className="size-ext-16" />
                </span>
                <Input
                  type="search"
                  value={search}
                  onChange={(event) => setSearch(event.target.value)}
                  placeholder="Tìm theo tên hoặc địa điểm…"
                  className="min-w-0"
                />
              </span>
            </label>
            <div className="col-span-4 min-w-0 md:col-span-8 lg:col-span-3">
              <QuickFilterBar
                active={filters}
                onToggle={toggleFilter}
              />
            </div>
          </div>
          <p className="m-0 text-xs text-text-muted">Tìm kiếm và bộ lọc áp dụng trên các sự kiện đã tải.</p>
        </div>

        <div className="mt-7 min-w-0 md:mt-8">
          {view === 'calendar' ? (
            <Suspense fallback={<ListSkeleton />}>
              <EventsCalendar
                month={month}
                period={tab === 'past' ? 'past' : 'upcoming'}
                filters={{ status, locationType: '', q: '' }}
                cfpOnly={tab === 'cfp'}
                onMonthChange={(nextMonth) => updateParams({ month: nextMonth })}
                onResetFilters={clearFilters}
              />
            </Suspense>
          ) : error ? (
            <div role="alert" className="rounded-md border border-solid border-status-error-ring bg-status-error-surface p-5 text-sm text-status-error-text">
              <p className="mt-0 mb-4">Không tải được. Thử lại.</p>
              <Button variant="destructive-outline" onClick={() => setRetry((value) => value + 1)}>
                <RotateCcw className="size-ext-16" aria-hidden="true" /> Tải lại
              </Button>
            </div>
          ) : loading && events.length === 0 ? (
            <ListSkeleton />
          ) : visibleEvents.length === 0 ? (
            <div className="rounded-md border border-solid border-border-hairline bg-surface-base p-5 shadow-card">
              <h2 className="mt-0 mb-2 text-lg font-semibold leading-heading text-text-strong">Không có sự kiện phù hợp.</h2>
              <p className="mt-0 mb-4 text-sm text-text-muted">Xóa bộ lọc để xem lại.</p>
              <Button variant="outline" onClick={clearFilters} disabled={!hasFilters}>Xóa bộ lọc</Button>
            </div>
          ) : (
            <>
              <DateGroupedEventList events={visibleEvents} />
              {meta && meta.page < meta.total_pages ? (
                <div className="mt-7 flex justify-center">
                  <Button loading={loading} onClick={() => updateParams({ page: String(page + 1) })}>Tải thêm sự kiện</Button>
                </div>
              ) : null}
            </>
          )}
        </div>
      </div>
    </main>
  );
}

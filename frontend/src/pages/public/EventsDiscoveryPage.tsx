import { useEffect, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { Search } from 'lucide-react';
import { EventCard } from '../../components/events/EventCard';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Alert } from '../../components/ui/Alert';
import { Pagination } from '../../components/ui/Pagination';
import { Card } from '../../components/ui/Card';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import type { EventStatus, EventSummaryView, ListResponse, LocationType } from '../../types/api';

export function EventsDiscoveryPage() {
  const [searchParams, setSearchParams] = useSearchParams();

  const status = (searchParams.get('status') as EventStatus | 'all' | null) || 'published';
  const locationType = (searchParams.get('location_type') as LocationType | '' | null) || '';
  const sort = searchParams.get('sort') || 'starts_at';
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);
  const qParam = searchParams.get('q') || '';

  const [searchInput, setSearchInput] = useState(qParam);
  const [result, setResult] = useState<ListResponse<EventSummaryView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const trimmed = searchInput.trim();
      if (trimmed !== qParam) {
        const next = new URLSearchParams(searchParams);
        if (trimmed.length >= 2) {
          next.set('q', trimmed);
        } else if (trimmed.length === 0) {
          next.delete('q');
        }
        next.set('page', '1');
        setSearchParams(next, { replace: true });
      }
    }, 300);
    return () => window.clearTimeout(timer);
  }, [searchInput, qParam, searchParams, setSearchParams]);

  useEffect(() => {
    const controller = new AbortController();

    const query: Record<string, string | number | undefined> = {
      sort,
      page,
      page_size: 12,
    };
    if (status !== 'all') {
      query.status = status;
    }
    if (locationType) {
      query.location_type = locationType;
    }
    if (qParam.trim().length >= 2) {
      query.q = qParam.trim();
    }

    Promise.resolve()
      .then(() => {
        if (controller.signal.aborted) return null;
        setLoading(true);
        setErrorMsg(null);
        return apiFetch<ListResponse<EventSummaryView>>('/api/v1/events', {
          query,
          signal: controller.signal,
        });
      })
      .then((res) => {
        if (res && !controller.signal.aborted) setResult(res);
      })
      .catch((err) => {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (!controller.signal.aborted) setErrorMsg(getFriendlyErrorMessage(err));
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });

    return () => controller.abort();
  }, [status, locationType, sort, page, qParam]);

  const updateParam = (key: string, value: string) => {
    const next = new URLSearchParams(searchParams);
    if (value) {
      next.set(key, value);
    } else {
      next.delete(key);
    }
    if (key !== 'page') {
      next.set('page', '1');
    }
    setSearchParams(next);
  };

  return (
    <div>
      <div className="page-header">
        <div>
          <h1 className="page-title">Khám phá sự kiện</h1>
          <p className="page-subtitle">
            Tham dự hoặc gửi đề xuất diễn giả cho các sự kiện công nghệ sắp diễn ra.
          </p>
        </div>
      </div>

      <Card compact className="mb-4">
        <div className="flex flex-wrap items-center gap-3">
          <div style={{ flex: '1 1 260px', position: 'relative' }}>
            <Search
              size={15}
              style={{
                position: 'absolute',
                left: 14,
                top: '50%',
                transform: 'translateY(-50%)',
                color: 'var(--text-subtle)',
              }}
              aria-hidden="true"
            />
            <input
              type="search"
              aria-label="Tìm kiếm sự kiện"
              className="input"
              style={{ paddingLeft: 38 }}
              placeholder="Tìm sự kiện theo tiêu đề hoặc địa điểm (tối thiểu 2 ký tự)..."
              value={searchInput}
              onChange={(e) => setSearchInput(e.target.value)}
            />
          </div>

          <select
            aria-label="Lọc trạng thái sự kiện"
            className="select"
            style={{ width: 'auto', minWidth: 160 }}
            value={status}
            onChange={(e) => updateParam('status', e.target.value)}
          >
            <option value="published">Đang mở</option>
            <option value="completed">Đã kết thúc</option>
            <option value="cancelled">Đã hủy</option>
            <option value="all">Tất cả công khai</option>
          </select>

          <select
            aria-label="Lọc hình thức tổ chức"
            className="select"
            style={{ width: 'auto', minWidth: 160 }}
            value={locationType}
            onChange={(e) => updateParam('location_type', e.target.value)}
          >
            <option value="">Mọi hình thức</option>
            <option value="in_person">Trực tiếp</option>
            <option value="online">Trực tuyến</option>
            <option value="hybrid">Kết hợp</option>
          </select>

          <select
            aria-label="Sắp xếp sự kiện"
            className="select"
            style={{ width: 'auto', minWidth: 170 }}
            value={sort}
            onChange={(e) => updateParam('sort', e.target.value)}
          >
            <option value="starts_at">Sắp diễn ra gần nhất</option>
            <option value="-starts_at">Diễn ra muộn nhất</option>
            <option value="-published_at">Mới công bố</option>
          </select>
        </div>
      </Card>

      {errorMsg ? (
        <Alert tone="destructive" className="mb-4">
          {errorMsg}
        </Alert>
      ) : null}

      {loading && !result ? (
        <LoadingState label="Đang tải danh sách sự kiện..." />
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title="Không tìm thấy sự kiện phù hợp"
          description="Hãy thử thay đổi từ khóa tìm kiếm hoặc bộ lọc trạng thái."
        />
      ) : (
        <>
          <div className="grid-3">
            {result.data.map((ev) => (
              <EventCard key={ev.id} event={ev} to={`/events/${ev.id}`} />
            ))}
          </div>
          <Pagination
            meta={result.meta}
            onPageChange={(nextPage) => updateParam('page', String(nextPage))}
          />
        </>
      )}
    </div>
  );
}

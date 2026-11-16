import { useEffect, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Plus, Search } from 'lucide-react';
import { Badge, Card } from '../../components/ui/Card';
import { Alert } from '../../components/ui/Alert';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Pagination } from '../../components/ui/Pagination';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { eventStatusBadgeTone, eventStatusLabel, formatDateRange } from '../../lib/format';
import type { EventStatus, EventSummaryView, ListResponse } from '../../types/api';

export function AdminEventsPage() {
  const [searchParams, setSearchParams] = useSearchParams();
  const status = (searchParams.get('status') as EventStatus | 'all' | null) || 'all';
  const sort = searchParams.get('sort') || '-starts_at';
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

    Promise.resolve()
      .then(() => {
        if (controller.signal.aborted) return null;
        setLoading(true);
        setErrorMsg(null);
        return apiFetch<ListResponse<EventSummaryView>>('/api/v1/admin/events', {
          query: {
            status: status === 'all' ? undefined : status,
            sort,
            q: qParam.trim().length >= 2 ? qParam.trim() : undefined,
            page,
            page_size: 20,
          },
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
  }, [status, sort, page, qParam]);

  const updateParam = (key: string, value: string) => {
    const next = new URLSearchParams(searchParams);
    if (value) next.set(key, value);
    else next.delete(key);
    if (key !== 'page') next.set('page', '1');
    setSearchParams(next);
  };

  return (
    <div className="flex flex-col gap-5">
      <div className="page-header" style={{ marginBottom: 0 }}>
        <div>
          <h1 className="page-title">Quản lý sự kiện</h1>
          <p className="page-subtitle">Tạo, chỉnh sửa, công bố, hủy sự kiện và cấu hình diễn giả.</p>
        </div>
        <Link to="/admin/events/new" className="btn btn-primary">
          <Plus size={15} />
          Tạo sự kiện mới
        </Link>
      </div>

      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <div style={{ flex: '1 1 240px', position: 'relative' }}>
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
              placeholder="Tìm sự kiện..."
              value={searchInput}
              onChange={(e) => setSearchInput(e.target.value)}
            />
          </div>

          <select
            aria-label="Lọc trạng thái"
            className="select"
            style={{ width: 'auto', minWidth: 160 }}
            value={status}
            onChange={(e) => updateParam('status', e.target.value)}
          >
            <option value="all">Tất cả trạng thái</option>
            <option value="draft">Bản nháp</option>
            <option value="published">Đang mở</option>
            <option value="completed">Đã kết thúc</option>
            <option value="cancelled">Đã hủy</option>
          </select>

          <select
            aria-label="Sắp xếp"
            className="select"
            style={{ width: 'auto', minWidth: 170 }}
            value={sort}
            onChange={(e) => updateParam('sort', e.target.value)}
          >
            <option value="-starts_at">Mới nhất theo ngày bắt đầu</option>
            <option value="starts_at">Cũ nhất theo ngày bắt đầu</option>
            <option value="-published_at">Mới công bố</option>
          </select>
        </div>
      </Card>

      {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

      {loading && !result ? (
        <LoadingState label="Đang tải danh sách sự kiện..." />
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title="Chưa có sự kiện nào"
          description="Nhấn Tạo sự kiện mới để khởi tạo bản nháp đầu tiên."
          action={
            <Link to="/admin/events/new" className="btn btn-primary">
              Tạo sự kiện mới
            </Link>
          }
        />
      ) : (
        <>
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th>Sự kiện</th>
                  <th>Trạng thái</th>
                  <th>Thời gian</th>
                  <th>Tham dự</th>
                  <th>Diễn giả</th>
                  <th>Thao tác</th>
                </tr>
              </thead>
              <tbody>
                {result.data.map((ev) => (
                  <tr key={ev.id}>
                    <td>
                      <Link
                        to={`/admin/events/${ev.id}`}
                        className="font-semibold"
                        style={{ textDecoration: 'underline' }}
                      >
                        {ev.title}
                      </Link>
                    </td>
                    <td>
                      <Badge tone={eventStatusBadgeTone(ev.status)}>
                        {eventStatusLabel(ev.status)}
                      </Badge>
                    </td>
                    <td className="tabular-nums text-xs text-muted">
                      {formatDateRange(ev.starts_at, ev.ends_at, ev.timezone)}
                    </td>
                    <td className="tabular-nums">
                      <div>
                        {ev.registered_count} / {ev.capacity}
                      </div>
                      {(ev.pending_application_count ?? 0) > 0 ? (
                        <div className="mt-1">
                          <Badge tone="neutral">{ev.pending_application_count} chờ duyệt</Badge>
                        </div>
                      ) : null}
                    </td>
                    <td className="tabular-nums">
                      {ev.speaker_application_window.enabled
                        ? `${ev.approved_speaker_count}${ev.max_speakers ? ` / ${ev.max_speakers}` : ''}`
                        : 'Tắt'}
                    </td>
                    <td>
                      <div className="flex items-center gap-2">
                        <Link to={`/admin/events/${ev.id}`} className="btn btn-secondary btn-sm">
                          Chi tiết
                        </Link>
                        {ev.status === 'draft' || ev.status === 'published' ? (
                          <Link
                            to={`/admin/events/${ev.id}/edit`}
                            className="btn btn-outline btn-sm"
                          >
                            Sửa
                          </Link>
                        ) : null}
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <Pagination meta={result.meta} onPageChange={(p) => updateParam('page', String(p))} />
        </>
      )}
    </div>
  );
}

import { useEffect, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { FileText } from 'lucide-react';
import { Badge, Card } from '../../components/ui/Card';
import { Alert } from '../../components/ui/Alert';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Pagination } from '../../components/ui/Pagination';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  computeEffectiveSubmissionStatus,
  formatEventDateTime,
  submissionStatusBadgeTone,
  submissionStatusLabel,
} from '../../lib/format';
import type { AdminSpeakerSubmissionSummaryView, ListResponse } from '../../types/api';

export function AdminReviewQueuePage() {
  const [searchParams, setSearchParams] = useSearchParams();
  const status = searchParams.get('status') || 'pending';
  const sort = searchParams.get('sort') || 'submitted_at';
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);

  const [result, setResult] =
    useState<ListResponse<AdminSpeakerSubmissionSummaryView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useEffect(() => {
    const controller = new AbortController();

    Promise.resolve()
      .then(() => {
        if (controller.signal.aborted) return null;
        setLoading(true);
        setErrorMsg(null);
        return apiFetch<ListResponse<AdminSpeakerSubmissionSummaryView>>(
          '/api/v1/admin/speaker-submissions',
          {
            query: {
              status: status === 'all' ? undefined : status,
              sort,
              page,
              page_size: 20,
            },
            signal: controller.signal,
          },
        );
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
  }, [status, sort, page]);

  const updateParam = (key: string, value: string) => {
    const next = new URLSearchParams(searchParams);
    next.set(key, value);
    if (key !== 'page') next.set('page', '1');
    setSearchParams(next);
  };

  return (
    <div className="flex flex-col gap-5">
      <div className="page-header" style={{ marginBottom: 0 }}>
        <div>
          <h1 className="page-title">Hàng chờ duyệt diễn giả</h1>
          <p className="page-subtitle">
            Xét duyệt các đề xuất diễn giả theo từng sự kiện, xem slide đính kèm và phản hồi ứng viên.
          </p>
        </div>
      </div>

      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <select
            aria-label="Lọc trạng thái đề xuất"
            className="select"
            style={{ width: 'auto', minWidth: 190 }}
            value={status}
            onChange={(e) => updateParam('status', e.target.value)}
          >
            <option value="pending">Chờ duyệt</option>
            <option value="approved">Đã duyệt</option>
            <option value="rejected">Bị từ chối</option>
            <option value="withdrawn">Đã rút</option>
            <option value="all">Tất cả trạng thái</option>
          </select>

          <select
            aria-label="Sắp xếp đề xuất"
            className="select"
            style={{ width: 'auto', minWidth: 190 }}
            value={sort}
            onChange={(e) => updateParam('sort', e.target.value)}
          >
            <option value="submitted_at">Nộp sớm nhất trước</option>
            <option value="-submitted_at">Mới nộp nhất trước</option>
          </select>
        </div>
      </Card>

      {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

      {loading && !result ? (
        <LoadingState label="Đang tải danh sách đề xuất..." />
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title="Không có đề xuất nào trong hàng chờ này"
          description="Thử chuyển bộ lọc sang Tất cả trạng thái để xem các đề xuất đã xét duyệt."
        />
      ) : (
        <>
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th>Chủ đề &amp; Sự kiện</th>
                  <th>Ứng viên</th>
                  <th>Trạng thái</th>
                  <th>Slide</th>
                  <th>Thời gian nộp</th>
                  <th>Thao tác</th>
                </tr>
              </thead>
              <tbody>
                {result.data.map((item) => {
                  const effectiveStatus = computeEffectiveSubmissionStatus(
                    item.status,
                    item.event.status,
                    item.effective_status,
                  );
                  const canReviewItem =
                    item.status === 'pending' && item.event.status === 'published';

                  return (
                    <tr key={item.id}>
                      <td>
                        <Link
                          to={`/admin/submissions/${item.id}`}
                          className="font-semibold"
                          style={{ textDecoration: 'underline' }}
                        >
                          {item.topic_title}
                        </Link>
                        <div className="text-xs text-subtle mt-1">{item.event.title}</div>
                      </td>
                      <td>
                        <div className="font-medium">{item.applicant.name}</div>
                        <div className="text-xs text-subtle">{item.applicant.email}</div>
                      </td>
                      <td>
                        <Badge tone={submissionStatusBadgeTone(effectiveStatus)}>
                          {submissionStatusLabel(effectiveStatus)}
                        </Badge>
                      </td>
                      <td>
                        {item.has_file ? (
                          <Badge tone="outline">
                            <FileText size={12} aria-hidden="true" />
                            Có slide
                          </Badge>
                        ) : (
                          <span className="text-xs text-subtle">Chưa có</span>
                        )}
                      </td>
                      <td className="tabular-nums text-xs text-muted">
                        {formatEventDateTime(item.submitted_at)}
                      </td>
                      <td>
                        <Link
                          to={`/admin/submissions/${item.id}`}
                          className={
                            canReviewItem ? 'btn btn-primary btn-sm' : 'btn btn-secondary btn-sm'
                          }
                        >
                          {canReviewItem ? 'Xem & Xét duyệt' : 'Xem chi tiết'}
                        </Link>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          <Pagination meta={result.meta} onPageChange={(p) => updateParam('page', String(p))} />
        </>
      )}
    </div>
  );
}

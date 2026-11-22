import { useEffect, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { FileText, Search } from 'lucide-react';
import { Badge, Card } from '../../components/ui/Card';
import { Alert } from '../../components/ui/Alert';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Pagination } from '../../components/ui/Pagination';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  computeEffectiveSubmissionStatus,
  fallbackStatusLabel,
  formatEventDateTime,
  submissionStatusBadgeTone,
  submissionStatusLabel,
} from '../../lib/format';
import { hasMinSearchTermLength } from '../../lib/search';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { useI18n } from '../../i18n/I18nContext';
import type { AdminSpeakerSubmissionSummaryView, ListResponse } from '../../types/api';

export function AdminReviewQueuePage() {
  const { t } = useI18n();
  useDocumentTitle(t('routes.adminReview'));
  const [searchParams, setSearchParams] = useSearchParams();
  const status = searchParams.get('status') || 'pending';
  const sort = searchParams.get('sort') || 'submitted_at';
  const qParam = searchParams.get('q') || '';
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);

  const [searchInput, setSearchInput] = useState(qParam);
  const [syncedQParam, setSyncedQParam] = useState(qParam);
  if (qParam !== syncedQParam) {
    setSyncedQParam(qParam);
    if (searchInput.trim() !== qParam) {
      setSearchInput(qParam);
    }
  }
  const [result, setResult] =
    useState<ListResponse<AdminSpeakerSubmissionSummaryView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const trimmed = searchInput.trim();
      if (trimmed !== qParam) {
        const next = new URLSearchParams(searchParams);
        if (hasMinSearchTermLength(trimmed)) {
          next.set('q', trimmed);
        } else if (trimmed.length === 0) {
          next.delete('q');
        } else {
          return;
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
        return apiFetch<ListResponse<AdminSpeakerSubmissionSummaryView>>(
          '/api/v1/admin/speaker-submissions',
          {
            query: {
              status: status === 'all' ? undefined : status,
              q: hasMinSearchTermLength(qParam) ? qParam.trim() : undefined,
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
  }, [status, sort, qParam, page]);

  const updateParam = (key: string, value: string) => {
    const next = new URLSearchParams(searchParams);
    if (value) next.set(key, value);
    else next.delete(key);
    if (key !== 'page') next.set('page', '1');
    setSearchParams(next);
  };

  return (
    <div className="flex flex-col gap-5">
      <div className="page-header mb-0">
        <div>
          <h1 className="page-title">{t('admin.submissions.queue.pageTitle')}</h1>
          <p className="page-subtitle">{t('admin.submissions.queue.pageSubtitle')}</p>
        </div>
      </div>

      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <div className="search-field-wrap">
            <Search size={15} className="search-field-icon" aria-hidden="true" />
            <input
              type="search"
              aria-label={t('admin.submissions.queue.searchAria')}
              className="input input-with-search-icon"
              maxLength={100}
              autoCorrect="off"
              autoCapitalize="none"
              spellCheck={false}
              placeholder={t('admin.submissions.queue.searchPlaceholder')}
              value={searchInput}
              onChange={(e) => setSearchInput(e.target.value)}
            />
          </div>

          <select
            aria-label={t('admin.submissions.queue.statusAria')}
            className="select select-min-190"
            value={status}
            onChange={(e) => updateParam('status', e.target.value)}
          >
            <option value="pending">{t('admin.submissions.queue.statusPending')}</option>
            <option value="revision_requested">
              {t('admin.submissions.queue.statusRevisionRequested')}
            </option>
            <option value="approved">{t('admin.submissions.queue.statusApproved')}</option>
            <option value="rejected">{t('admin.submissions.queue.statusRejected')}</option>
            <option value="withdrawn">{t('admin.submissions.queue.statusWithdrawn')}</option>
            <option value="revoked">{t('admin.submissions.queue.statusRevoked')}</option>
            <option value="all">{t('admin.submissions.queue.allStatuses')}</option>
          </select>

          <select
            aria-label={t('admin.submissions.queue.sortAria')}
            className="select select-min-190"
            value={sort}
            onChange={(e) => updateParam('sort', e.target.value)}
          >
            <option value="submitted_at">{t('admin.submissions.queue.sortOldest')}</option>
            <option value="-submitted_at">{t('admin.submissions.queue.sortNewest')}</option>
          </select>
        </div>
      </Card>

      {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

      {loading && !result ? (
        <LoadingState label={t('admin.submissions.queue.loading')} />
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title={t('admin.submissions.queue.emptyTitle')}
          description={t('admin.submissions.queue.emptyDesc')}
        />
      ) : (
        <>
          <div className="table-wrap" tabIndex={0} role="region" aria-label={t('tables.regions.adminReview')}>
            <table className="table table-responsive-cards">
              <thead>
                <tr>
                  <th scope="col">{t('tables.cols.topicAndEvent')}</th>
                  <th scope="col">{t('tables.cols.applicant')}</th>
                  <th scope="col">{t('tables.cols.status')}</th>
                  <th scope="col">{t('tables.cols.slides')}</th>
                  <th scope="col">{t('tables.cols.submittedAt')}</th>
                  <th scope="col">{t('tables.cols.actions')}</th>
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
                    (item.status === 'pending' || item.status === 'revision_requested') &&
                    item.event.status === 'published';

                  return (
                    <tr key={item.id}>
                      <td data-label={t('tables.cols.topicAndEvent')}>
                        <Link
                          to={`/admin/submissions/${item.id}`}
                          className="font-semibold link-underline"
                        >
                          {item.topic_title}
                        </Link>
                        <div className="text-xs text-subtle mt-1">{item.event.title}</div>
                      </td>
                      <td data-label={t('tables.cols.applicant')}>
                        <div className="font-medium">{item.applicant.name}</div>
                        <div className="text-xs text-subtle">{item.applicant.email}</div>
                      </td>
                      <td data-label={t('tables.cols.status')}>
                        <div className="flex items-center gap-1 flex-wrap">
                          <Badge tone={submissionStatusBadgeTone(effectiveStatus)}>
                            {submissionStatusLabel(effectiveStatus)}
                          </Badge>
                          {item.attendee_fallback &&
                          (item.attendee_fallback.requested ||
                            item.attendee_fallback.intent_status !== null) ? (
                            <Badge tone="outline">
                              {fallbackStatusLabel(
                                item.attendee_fallback.effective_status ??
                                  item.attendee_fallback.intent_status,
                              )}
                            </Badge>
                          ) : null}
                        </div>
                      </td>
                      <td data-label={t('tables.cols.slides')}>
                        {item.has_file ? (
                          <Badge tone="outline">
                            <FileText size={12} aria-hidden="true" />
                            {t('admin.submissions.queue.hasSlides')}
                          </Badge>
                        ) : (
                          <span className="text-xs text-subtle">
                            {t('admin.submissions.queue.noSlides')}
                          </span>
                        )}
                      </td>
                      <td data-label={t('tables.cols.submittedAt')} className="tabular-nums text-xs text-muted">
                        {formatEventDateTime(item.submitted_at)}
                      </td>
                      <td data-label={t('tables.cols.actions')}>
                        <Link
                          to={`/admin/submissions/${item.id}`}
                          className={
                            canReviewItem ? 'btn btn-primary btn-sm' : 'btn btn-secondary btn-sm'
                          }
                        >
                          {canReviewItem
                            ? t('admin.submissions.queue.reviewBtn')
                            : t('admin.submissions.queue.detailBtn')}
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

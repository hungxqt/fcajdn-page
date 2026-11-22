import { useEffect, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Copy, Plus, Search } from 'lucide-react';
import { CloneEventModal } from '../../components/admin/CloneEventModal';
import { Badge, Card } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Pagination } from '../../components/ui/Pagination';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { eventStatusBadgeTone, eventStatusLabel, formatDateRange } from '../../lib/format';
import { hasMinSearchTermLength } from '../../lib/search';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { useI18n } from '../../i18n/I18nContext';
import type { AdminEventSummaryView, EventStatus, ListResponse } from '../../types/api';

export function AdminEventsPage() {
  const { t } = useI18n();
  useDocumentTitle(t('routes.adminEvents'));
  const [searchParams, setSearchParams] = useSearchParams();
  const status = (searchParams.get('status') as EventStatus | 'all' | null) || 'all';
  const sort = searchParams.get('sort') || '-starts_at';
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);
  const qParam = searchParams.get('q') || '';

  const [searchInput, setSearchInput] = useState(qParam);
  const [result, setResult] = useState<ListResponse<AdminEventSummaryView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [cloneTarget, setCloneTarget] = useState<AdminEventSummaryView | null>(null);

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
        return apiFetch<ListResponse<AdminEventSummaryView>>('/api/v1/admin/events', {
          query: {
            status: status === 'all' ? undefined : status,
            sort,
            q: hasMinSearchTermLength(qParam) ? qParam.trim() : undefined,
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
      <div className="page-header mb-0">
        <div>
          <h1 className="page-title">{t('admin.events.list.pageTitle')}</h1>
          <p className="page-subtitle">{t('admin.events.list.pageSubtitle')}</p>
        </div>
        <Link to="/admin/events/new" className="btn btn-primary">
          <Plus size={15} />
          {t('admin.events.list.createBtn')}
        </Link>
      </div>

      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <div className="search-field-wrap">
            <Search size={15} className="search-field-icon" aria-hidden="true" />
            <input
              type="search"
              aria-label={t('admin.events.list.searchAria')}
              className="input input-with-search-icon"
              maxLength={100}
              autoCorrect="off"
              autoCapitalize="none"
              spellCheck={false}
              placeholder={t('admin.events.list.searchPlaceholder')}
              value={searchInput}
              onChange={(e) => setSearchInput(e.target.value)}
            />
          </div>

          <select
            aria-label={t('admin.events.list.statusAria')}
            className="select select-min-160"
            value={status}
            onChange={(e) => updateParam('status', e.target.value)}
          >
            <option value="all">{t('admin.events.list.allStatuses')}</option>
            <option value="draft">{t('admin.events.list.optDraft')}</option>
            <option value="published">{t('admin.events.list.optPublished')}</option>
            <option value="completed">{t('admin.events.list.optCompleted')}</option>
            <option value="cancelled">{t('admin.events.list.optCancelled')}</option>
          </select>

          <select
            aria-label={t('admin.events.list.sortAria')}
            className="select select-min-170"
            value={sort}
            onChange={(e) => updateParam('sort', e.target.value)}
          >
            <option value="-starts_at">{t('admin.events.list.sortNewestStart')}</option>
            <option value="starts_at">{t('admin.events.list.sortOldestStart')}</option>
            <option value="-published_at">{t('admin.events.list.sortNewestPublished')}</option>
          </select>
        </div>
      </Card>

      {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

      {loading && !result ? (
        <LoadingState label={t('admin.events.list.loading')} />
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title={t('admin.events.list.emptyTitle')}
          description={t('admin.events.list.emptyDesc')}
          action={
            <Link to="/admin/events/new" className="btn btn-primary">
              {t('admin.events.list.createBtn')}
            </Link>
          }
        />
      ) : (
        <>
          <div className="table-wrap" tabIndex={0} role="region" aria-label={t('tables.regions.adminEvents')}>
            <table className="table table-responsive-cards">
              <thead>
                <tr>
                  <th scope="col">{t('tables.cols.event')}</th>
                  <th scope="col">{t('tables.cols.status')}</th>
                  <th scope="col">{t('tables.cols.time')}</th>
                  <th scope="col">{t('tables.cols.attendees')}</th>
                  <th scope="col">{t('tables.cols.speaker')}</th>
                  <th scope="col">{t('tables.cols.actions')}</th>
                </tr>
              </thead>
              <tbody>
                {result.data.map((ev) => {
                  const generalReg = ev.general_registered_count ?? ev.registered_count;
                  const extraReg = ev.extra_registered_count ?? 0;
                  const activeAllocExtra = ev.active_allocated_extra_count ?? 0;
                  const stalledCount =
                    ev.status === 'completed' || ev.status === 'cancelled'
                      ? 0
                      : (ev.stalled_pending_count ?? 0);

                  return (
                    <tr key={ev.id}>
                      <td data-label={t('tables.cols.event')}>
                        <Link
                          to={`/admin/events/${ev.id}`}
                          className="font-semibold link-underline"
                        >
                          {ev.title}
                        </Link>
                      </td>
                      <td data-label={t('tables.cols.status')}>
                        <Badge tone={eventStatusBadgeTone(ev.status)}>
                          {eventStatusLabel(ev.status)}
                        </Badge>
                      </td>
                      <td data-label={t('tables.cols.time')} className="tabular-nums text-xs text-muted">
                        {formatDateRange(ev.starts_at, ev.ends_at)}
                      </td>
                      <td data-label={t('tables.cols.attendees')} className="tabular-nums">
                        <div className="flex items-center gap-1 flex-wrap">
                          <span>
                            {generalReg} / {ev.capacity}
                          </span>
                          {extraReg > 0 ? (
                            <Badge tone="ink">
                              {t('admin.events.list.extraBadge', { count: extraReg })}
                            </Badge>
                          ) : null}
                          {activeAllocExtra > 0 ? (
                            <Badge tone="outline">
                              {t('admin.events.list.extraPendingBadge', {
                                count: activeAllocExtra,
                              })}
                            </Badge>
                          ) : null}
                        </div>
                        {ev.venue_capacity_limit ? (
                          <div className="text-xs text-subtle mt-1">
                            {t('admin.events.list.venueLimitLine', {
                              limit: ev.venue_capacity_limit,
                            })}
                          </div>
                        ) : null}
                        {(ev.pending_application_count ?? 0) > 0 ||
                        (ev.waitlisted_count ?? 0) > 0 ||
                        stalledCount > 0 ? (
                          <div className="mt-1 pill-balance-row">
                            {(ev.pending_application_count ?? 0) > 0 ? (
                              <Badge tone="neutral">
                                {t('admin.events.list.pendingBadge', {
                                  count: ev.pending_application_count ?? 0,
                                })}
                              </Badge>
                            ) : null}
                            {(ev.waitlisted_count ?? 0) > 0 ? (
                              <Badge tone="outline">
                                {t('admin.events.list.waitlistBadge', {
                                  count: ev.waitlisted_count ?? 0,
                                })}
                              </Badge>
                            ) : null}
                            {stalledCount > 0 ? (
                              <Badge tone="destructive">
                                {t('admin.events.list.stalledBadge', { count: stalledCount })}
                              </Badge>
                            ) : null}
                          </div>
                        ) : null}
                      </td>
                      <td data-label={t('tables.cols.speaker')} className="tabular-nums">
                        {ev.speaker_application_window.enabled
                          ? `${ev.approved_speaker_count}${ev.max_speakers ? ` / ${ev.max_speakers}` : ''}`
                          : t('admin.events.list.speakerOff')}
                      </td>
                      <td data-label={t('tables.cols.actions')}>
                        <div className="flex items-center gap-2 flex-wrap">
                          <Link to={`/admin/events/${ev.id}`} className="btn btn-secondary btn-sm">
                            {t('admin.events.list.detailBtn')}
                          </Link>
                          {ev.status === 'draft' || ev.status === 'published' ? (
                            <Link
                              to={`/admin/events/${ev.id}/edit`}
                              className="btn btn-outline btn-sm"
                            >
                              {t('admin.events.list.editBtn')}
                            </Link>
                          ) : null}
                          <Button
                            variant="outline"
                            size="sm"
                            aria-label={t('admin.events.list.cloneAria', { title: ev.title })}
                            onClick={() => setCloneTarget(ev)}
                          >
                            <Copy size={13} aria-hidden="true" />
                            {t('admin.events.list.cloneBtn')}
                          </Button>
                        </div>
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

      <CloneEventModal
        open={Boolean(cloneTarget)}
        source={cloneTarget}
        onClose={() => setCloneTarget(null)}
      />
    </div>
  );
}

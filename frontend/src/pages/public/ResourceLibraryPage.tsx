import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { X } from 'lucide-react';
import { Link, useSearchParams } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import { ReportResourceDialog } from '../../components/resources/ReportResourceDialog';
import { ResourceCard } from '../../components/resources/ResourceCard';
import { ResourceFilters } from '../../components/resources/ResourceFilters';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Pagination } from '../../components/ui/Pagination';
import { useAuth } from '../../context/AuthContext';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { withNextParam } from '../../lib/redirect';
import {
  getResourceFacets,
  getResourceSlideDownloadUrl,
  listPublicResources,
  trackResourceAccess,
  type ResourceSortOption,
} from '../../lib/resourcesApi';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type {
  PageMeta,
  ResourceFacetsView,
  ResourceKind,
  ResourceLibraryItemView,
  ResourceReportReason,
  ResourceSourceKind,
} from '../../types/api';

function parseSortParam(raw: string | null): ResourceSortOption {
  if (raw === 'recent' || raw === 'popular') return raw;
  return 'featured';
}

function parsePageParam(raw: string | null): number {
  const n = Number(raw);
  return Number.isInteger(n) && n >= 1 ? n : 1;
}

export function ResourceLibraryPage() {
  useDocumentTitle('Community Resource Library');
  const { user, isAdmin } = useAuth();
  const [searchParams, setSearchParams] = useSearchParams();

  const q = searchParams.get('q') ?? '';
  const kind = searchParams.get('kind') ?? '';
  const tag = searchParams.get('tag') ?? '';
  const eventId = searchParams.get('event_id') ?? '';
  const seriesId = searchParams.get('series_id') ?? '';
  const featuredOnly = searchParams.get('featured') === 'true';
  const sort = parseSortParam(searchParams.get('sort'));
  const page = parsePageParam(searchParams.get('page'));

  const [draftOverride, setDraftOverride] = useState<string | null>(null);
  const searchDraft = draftOverride ?? q;
  const [searchError, setSearchError] = useState<string | null>(null);

  const [items, setItems] = useState<ResourceLibraryItemView[]>([]);
  const [meta, setMeta] = useState<PageMeta>({
    page: 1,
    page_size: 24,
    total_pages: 0,
    total_items: 0,
  });
  const [facets, setFacets] = useState<ResourceFacetsView | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [slideError, setSlideError] = useState<string | null>(null);
  const [downloadingId, setDownloadingId] = useState<string | null>(null);
  const [reportTarget, setReportTarget] = useState<ResourceLibraryItemView | null>(null);
  const [reportNotice, setReportNotice] = useState<string | null>(null);
  const hasLoadedRef = useRef(false);

  const updateParams = useCallback(
    (mutate: (next: URLSearchParams) => void) => {
      const next = new URLSearchParams(searchParams);
      mutate(next);
      setSearchParams(next, { replace: false });
    },
    [searchParams, setSearchParams],
  );

  const loadFacets = useCallback(async (signal?: AbortSignal) => {
    try {
      const data = await getResourceFacets(signal);
      if (!signal?.aborted) setFacets(data);
    } catch {
      // Facets are non-blocking progressive filters.
    }
  }, []);

  const loadResources = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      const skipSpinner = silent && hasLoadedRef.current;
      if (!skipSpinner) {
        setLoading(true);
        setError(null);
      }
      try {
        const res = await listPublicResources(
          {
            q: q || undefined,
            kind: (kind || undefined) as ResourceKind | ResourceSourceKind | undefined,
            tag: tag || undefined,
            event_id: eventId || undefined,
            series_id: seriesId || undefined,
            featured: featuredOnly || undefined,
            sort,
            page,
            per_page: 24,
          },
          signal,
        );
        if (!signal?.aborted) {
          setItems(Array.isArray(res?.data) ? res.data : []);
          if (res?.meta) {
            setMeta(res.meta);
          }
          setError(null);
          hasLoadedRef.current = true;
        }
      } catch (err) {
        if (!signal?.aborted && !skipSpinner) {
          setError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted && !skipSpinner) setLoading(false);
      }
    },
    [eventId, featuredOnly, kind, page, q, seriesId, sort, tag],
  );

  useEventStream({
    module: 'realtime.event_resources',
    topics: ['public:resources'],
    onEvent: () => {
      void loadResources(undefined, true);
      void loadFacets();
    },
    onResync: () => {
      void loadResources(undefined, true);
      void loadFacets();
    },
  });

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadFacets(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadFacets]);

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadResources(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadResources]);

  const handleSubmitSearch = (e: FormEvent) => {
    e.preventDefault();
    const trimmed = searchDraft.trim();
    if (trimmed.length === 1) {
      setSearchError('Enter at least 2 characters to search.');
      return;
    }
    setSearchError(null);
    setDraftOverride(null);
    updateParams((next) => {
      if (trimmed) next.set('q', trimmed);
      else next.delete('q');
      next.delete('page');
    });
  };

  const handleResetFilters = () => {
    setDraftOverride(null);
    setSearchError(null);
    setSearchParams(new URLSearchParams());
  };

  const handleTrackAccess = (item: ResourceLibraryItemView) => {
    void trackResourceAccess(item.source_kind, item.id)
      .then((res) => {
        setItems((prev) =>
          prev.map((row) =>
            row.source_kind === res.source_kind && row.id === res.id
              ? { ...row, access_count: res.access_count }
              : row,
          ),
        );
      })
      .catch(() => {
        // Non-blocking best-effort click counter.
      });
  };

  const handleDownloadSlide = async (item: ResourceLibraryItemView) => {
    if (downloadingId) return;
    setSlideError(null);
    setDownloadingId(item.id);
    try {
      const res = await getResourceSlideDownloadUrl(item.id);
      setItems((prev) =>
        prev.map((row) =>
          row.source_kind === item.source_kind && row.id === item.id
            ? { ...row, access_count: row.access_count + 1 }
            : row,
        ),
      );
      window.open(res.download_url, '_blank', 'noopener,noreferrer');
    } catch (err) {
      setSlideError(getFriendlyErrorMessage(err));
    } finally {
      setDownloadingId(null);
    }
  };

  const handleReportSubmitted = (
    target: ResourceLibraryItemView,
    reason: ResourceReportReason,
  ) => {
    setReportNotice(
      `Thanks for flagging "${target.title}". Organizers will review your report shortly.`,
    );
    if (reason === 'broken_link' && target.source_kind === 'community_resource') {
      setItems((prev) =>
        prev.map((row) =>
          row.source_kind === target.source_kind &&
          row.id === target.id &&
          row.health_status === 'healthy'
            ? { ...row, health_status: 'needs_review' }
            : row,
        ),
      );
    }
  };

  const hasActiveFilters = Boolean(q || kind || tag || eventId || seriesId || featuredOnly);
  const currentEventLabel = eventId
    ? (facets?.events ?? []).find((ev) => ev.id === eventId)?.title ?? 'Selected event'
    : null;
  const loginNextHref = withNextParam(
    '/login',
    `/resources${searchParams.toString() ? `?${searchParams.toString()}` : ''}`,
  );

  return (
    <div className="ui-flex flex-col gap-6">
      <header className="ui-flex flex-wrap items-end justify-between gap-4 border-0 border-b border-solid border-border-hairline pb-6">
        <div className="min-w-0 flex-1 basis-96">
          <p className="ui-m-0 font-mono text-xs font-medium uppercase tracking-heading text-text-muted">
            Knowledge archive
          </p>
          <h1 className="ui-m-0 pt-2 text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">
            Community Resource Library
          </h1>
          <p className="ui-m-0 mt-2 text-text-muted">
            Search slides, talk recordings, companion code repositories, event recaps, photo albums, and organizer guides.
          </p>
        </div>
        <div className="ui-flex flex-wrap gap-2">
          <Button asChild variant="outline">
            <Link to="/events">Browse events</Link>
          </Button>
          {isAdmin ? (
            <Button asChild variant="outline">
              <Link to="/admin/resources">Manage resources</Link>
            </Button>
          ) : null}
        </div>
      </header>

      <ResourceFilters
        searchDraft={searchDraft}
        searchError={searchError}
        kind={kind}
        tag={tag}
        seriesId={seriesId}
        featuredOnly={featuredOnly}
        sort={sort}
        facets={facets}
        hasActiveFilters={hasActiveFilters}
        onSearchDraftChange={(val) => {
          setDraftOverride(val);
          if (searchError && val.trim().length !== 1) setSearchError(null);
        }}
        onSubmitSearch={handleSubmitSearch}
        onKindChange={(nextKind) =>
          updateParams((next) => {
            if (nextKind) next.set('kind', nextKind);
            else next.delete('kind');
            next.delete('page');
          })
        }
        onTagChange={(nextTag) =>
          updateParams((next) => {
            if (nextTag) next.set('tag', nextTag);
            else next.delete('tag');
            next.delete('page');
          })
        }
        onSeriesChange={(nextSeries) =>
          updateParams((next) => {
            if (nextSeries) next.set('series_id', nextSeries);
            else next.delete('series_id');
            next.delete('page');
          })
        }
        onFeaturedChange={(nextFeatured) =>
          updateParams((next) => {
            if (nextFeatured) next.set('featured', 'true');
            else next.delete('featured');
            next.delete('page');
          })
        }
        onSortChange={(nextSort) =>
          updateParams((next) => {
            if (nextSort === 'featured') next.delete('sort');
            else next.set('sort', nextSort);
            next.delete('page');
          })
        }
        onResetFilters={handleResetFilters}
      />

      {currentEventLabel ? (
        <div className="ui-flex flex-wrap items-center gap-2 text-xs text-text-muted">
          <span>Filtering by event:</span>
          <span className="ui-inline-flex items-center gap-1.5 rounded-lg border border-solid border-border-hairline bg-surface-muted px-2.5 py-1 font-medium text-text-strong">
            {currentEventLabel}
            <button
              type="button"
              aria-label="Clear event filter"
              onClick={() =>
                updateParams((next) => {
                  next.delete('event_id');
                  next.delete('page');
                })
              }
              className="cursor-pointer border-0 bg-transparent p-0 text-text-muted hover:text-text-strong"
            >
              <X size={12} aria-hidden="true" />
            </button>
          </span>
        </div>
      ) : null}

      <div aria-live="polite" className="text-sm text-text-muted">
        {loading
          ? 'Loading resources...'
          : meta.total_items === 1
            ? '1 matching resource'
            : `${meta.total_items} matching resources`}
      </div>

      {reportNotice ? <Alert tone="success">{reportNotice}</Alert> : null}
      {slideError ? <Alert tone="destructive">{slideError}</Alert> : null}

      {error ? (
        <Alert
          tone="destructive"
          title="Could not load resources"
          action={
            <Button type="button" size="sm" variant="secondary" onClick={() => void loadResources()}>
              Retry
            </Button>
          }
        >
          {error}
        </Alert>
      ) : loading ? (
        <LoadingState label="Loading community resources..." />
      ) : items.length === 0 ? (
        <EmptyState
          title={hasActiveFilters ? 'No matching resources found' : 'No resources yet'}
          description={
            hasActiveFilters
              ? 'Use Reset filters or try a different search.'
              : 'Approved slides, recordings, code repositories, and curated AWS guides will appear here.'
          }
        />
      ) : (
        <>
          <div className="grid grid-cols-1 gap-4 md:grid-cols-2 lg:grid-cols-3">
            {items.map((item) => (
              <ResourceCard
                key={`${item.source_kind}:${item.id}`}
                item={item}
                downloading={downloadingId === item.id}
                isAuthenticated={Boolean(user)}
                loginNextHref={loginNextHref}
                onDownloadSlide={(row) => void handleDownloadSlide(row)}
                onTrackAccess={handleTrackAccess}
                onSelectTag={(selectedTag) =>
                  updateParams((next) => {
                    next.set('tag', selectedTag);
                    next.delete('page');
                  })
                }
                onReport={(row) => setReportTarget(row)}
              />
            ))}
          </div>

          <Pagination
            meta={meta}
            onPageChange={(nextPage) =>
              updateParams((next) => {
                if (nextPage <= 1) next.delete('page');
                else next.set('page', String(nextPage));
              })
            }
          />
        </>
      )}

      <ReportResourceDialog
        target={reportTarget}
        isAuthenticated={Boolean(user)}
        loginNextHref={loginNextHref}
        onClose={() => setReportTarget(null)}
        onSubmitted={handleReportSubmitted}
      />
    </div>
  );
}

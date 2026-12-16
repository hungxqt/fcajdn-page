import { useCallback, useEffect, useRef, useState } from 'react';
import { ArrowLeft, RefreshCw, ShieldCheck } from 'lucide-react';
import { Link, useParams, useSearchParams } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import { DirectoryConsentModal } from '../../components/directory/DirectoryConsentModal';
import { DirectoryMemberCard } from '../../components/directory/DirectoryMemberCard';
import { Alert } from '../../components/ui/Alert';
import { Badge } from '../../components/ui/shadcn/badge';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { ConfirmDialog } from '../../components/ui/ConfirmDialog';
import { EmptyState } from '../../components/ui/Feedback';
import { SelectField, TextInput } from '../../components/ui/FormFields';
import { Pagination } from '../../components/ui/Pagination';
import {
  ApiError,
  apiFetch,
  getEventDirectory,
  getMyDirectoryConsent,
  getTagSuggestions,
  withdrawMyDirectoryConsent,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type {
  DirectoryConsentView,
  DirectoryListResponse,
  EventView,
  TagSuggestionView,
} from '../../types/api';

const PAGE_SIZE = 12;

export function EventDirectoryPage() {
  const { eventId } = useParams<{ eventId: string }>();
  const [searchParams, setSearchParams] = useSearchParams();

  const [event, setEvent] = useState<EventView | null>(null);
  const [directory, setDirectory] = useState<DirectoryListResponse | null>(null);
  const [fallbackConsent, setFallbackConsent] = useState<DirectoryConsentView | null>(null);
  const [suggestions, setSuggestions] = useState<TagSuggestionView[]>([]);

  const [loading, setLoading] = useState(true);
  const [errorCode, setErrorCode] = useState<string | null>(null);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const [searchDraft, setSearchDraft] = useState(() => searchParams.get('q') ?? '');
  const [debouncedQ, setDebouncedQ] = useState(() => (searchParams.get('q') ?? '').trim());
  const role = searchParams.get('role') ?? 'all';
  const experience = searchParams.get('experience') ?? 'all';
  const occupation = searchParams.get('occupation') ?? 'all';
  const activeTag = searchParams.get('tag') ?? '';
  const rawPage = Number.parseInt(searchParams.get('page') ?? '1', 10);
  const page = Number.isFinite(rawPage) && rawPage > 0 ? rawPage : 1;

  const [consentModalOpen, setConsentModalOpen] = useState(false);
  const [withdrawConfirmOpen, setWithdrawConfirmOpen] = useState(false);
  const [withdrawing, setWithdrawing] = useState(false);
  const [statusNotice, setStatusNotice] = useState<string | null>(null);

  const reqCounter = useRef(0);
  const directoryRef = useRef(directory);
  useEffect(() => {
    directoryRef.current = directory;
  }, [directory]);

  useDocumentTitle(event ? `${event.title} · Networking Directory` : 'Networking Directory');

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const nextQ = searchDraft.trim();
      setDebouncedQ(nextQ);
    }, 220);
    return () => window.clearTimeout(timer);
  }, [searchDraft]);

  const updateFilterParam = useCallback(
    (updates: Record<string, string | null>) => {
      setSearchParams(
        (prev) => {
          const next = new URLSearchParams(prev);
          for (const [k, v] of Object.entries(updates)) {
            if (!v || v === 'all') next.delete(k);
            else next.set(k, v);
          }
          if (!('page' in updates)) {
            next.delete('page');
          }
          return next;
        },
        { replace: true },
      );
    },
    [setSearchParams],
  );

  useEffect(() => {
    const existingQ = (searchParams.get('q') ?? '').trim();
    if (existingQ !== debouncedQ) {
      updateFilterParam({ q: debouncedQ || null });
    }
  }, [debouncedQ, searchParams, updateFilterParam]);

  useEffect(() => {
    const controller = new AbortController();
    getTagSuggestions(controller.signal)
      .then((res) => {
        if (!controller.signal.aborted) setSuggestions(res.tags);
      })
      .catch(() => {
        // Non-critical static taxonomy lookup.
      });
    return () => controller.abort();
  }, []);

  const loadDirectory = useCallback(async (silent = false) => {
    if (!eventId) return;
    const myReq = ++reqCounter.current;
    const controller = new AbortController();
    const skipSpinner = silent && directoryRef.current !== null;
    if (!skipSpinner) {
      setLoading(true);
      setErrorCode(null);
      setErrorMessage(null);
      setFallbackConsent(null);
    }

    try {
      const [evRes, dirRes] = await Promise.all([
        apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`, {
          signal: controller.signal,
        }),
        getEventDirectory(
          eventId,
          {
            q: debouncedQ || undefined,
            role,
            experience,
            occupation,
            tag: activeTag || undefined,
            page,
            per_page: PAGE_SIZE,
          },
          controller.signal,
        ),
      ]);
      if (myReq !== reqCounter.current) return;
      setEvent(evRes);
      setDirectory(dirRes);
      setErrorCode(null);
      setErrorMessage(null);
    } catch (err) {
      if (myReq !== reqCounter.current || controller.signal.aborted) return;
      if (skipSpinner) return;
      if (err instanceof ApiError) {
        setErrorCode(err.code);
        setErrorMessage(getFriendlyErrorMessage(err));
        if (err.code === 'directory_disabled') {
          try {
            const consent = await getMyDirectoryConsent(eventId);
            if (myReq === reqCounter.current) {
              setFallbackConsent(consent);
            }
          } catch {
            // Ignore secondary lookup failure.
          }
        }
      } else {
        setErrorCode('unknown');
        setErrorMessage(getFriendlyErrorMessage(err));
      }
      setDirectory(null);
    } finally {
      if (myReq === reqCounter.current && !skipSpinner) setLoading(false);
    }
  }, [activeTag, debouncedQ, eventId, experience, occupation, page, role]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadDirectory();
    });
    return () => {
      active = false;
    };
  }, [loadDirectory]);

  const resolvedEventId = event?.id ?? eventId ?? '';

  useEventStream({
    module: 'realtime.community',
    topics: resolvedEventId ? [`event:${resolvedEventId}:directory`] : [],
    enabled: Boolean(resolvedEventId),
    onEvent: () => void loadDirectory(true),
    onResync: () => void loadDirectory(true),
  });

  useEventStream({
    module: 'realtime.event_details',
    topics: resolvedEventId ? [`event:${resolvedEventId}:detail`] : [],
    enabled: Boolean(resolvedEventId),
    onEvent: () => void loadDirectory(true),
    onResync: () => void loadDirectory(true),
  });

  const activeConsent = directory?.my_consent ?? fallbackConsent;
  const hasActiveFilters = Boolean(
    debouncedQ || role !== 'all' || experience !== 'all' || occupation !== 'all' || activeTag,
  );

  const handleResetFilters = () => {
    setSearchDraft('');
    setDebouncedQ('');
    setSearchParams({}, { replace: true });
  };

  const handleConfirmWithdraw = async () => {
    if (!eventId || withdrawing) return;
    setWithdrawing(true);
    try {
      const updated = await withdrawMyDirectoryConsent(eventId);
      setWithdrawConfirmOpen(false);
      setFallbackConsent(updated);
      setStatusNotice('Your card was removed from this event’s directory immediately.');
      await loadDirectory();
    } catch (err) {
      setWithdrawConfirmOpen(false);
      setStatusNotice(getFriendlyErrorMessage(err));
    } finally {
      setWithdrawing(false);
    }
  };

  const suggestionLabels = new Map(suggestions.map((s) => [s.slug, s.label]));

  return (
    <div className="mx-auto flex w-full max-w-6xl flex-col gap-5">
      <div>
        <Button asChild variant="secondary" size="sm">
          <Link to={eventId ? `/events/${encodeURIComponent(eventId)}` : '/events'}>
            <ArrowLeft className="size-4" aria-hidden="true" />
            Back to event
          </Link>
        </Button>
      </div>

      <header className="flex flex-col gap-3 sm:flex-row sm:items-end sm:justify-between">
        <div className="flex flex-col gap-1.5">
          <p className="m-0 text-xs font-semibold uppercase tracking-wide text-text-muted">
            {event?.title ?? 'Event'}
          </p>
          <div className="flex flex-wrap items-center gap-2.5">
            <h1 className="page-title m-0">Attendee Networking Directory</h1>
            {directory ? (
              <Badge variant="primary">
                {directory.facets.total_opted_in}{' '}
                {directory.facets.total_opted_in === 1 ? 'member listed' : 'members listed'}
              </Badge>
            ) : null}
          </div>
          <p className="m-0 text-sm text-text-muted">
            Visible only to confirmed participants, approved speakers, and event organizers of this event.
          </p>
        </div>

        {activeConsent && activeConsent.can_opt_in ? (
          <div className="flex flex-wrap items-center gap-2">
            {activeConsent.opted_in ? (
              <Button
                variant="outline"
                size="md"
                onClick={() => setWithdrawConfirmOpen(true)}
              >
                Leave directory
              </Button>
            ) : null}
            <Button
              variant={activeConsent.opted_in ? 'secondary' : 'primary'}
              size="md"
              onClick={() => setConsentModalOpen(true)}
            >
              {activeConsent.opted_in ? 'Manage my card' : 'Join directory'}
            </Button>
          </div>
        ) : null}
      </header>

      {statusNotice ? <Alert tone="success">{statusNotice}</Alert> : null}

      {activeConsent && !errorMessage ? (
        <Card>
          <div className="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
            <div className="flex items-start gap-2.5">
              <ShieldCheck className="mt-0.5 size-5 shrink-0 text-action-primary" aria-hidden="true" />
              <div className="flex flex-col gap-0.5">
                <p className="m-0 text-sm font-semibold text-text-strong">
                  {activeConsent.opted_in
                    ? 'You are listed in this event’s directory'
                    : activeConsent.can_opt_in
                      ? 'Opt-in is off by default — your profile is currently hidden'
                      : 'Staff / Organizer read access'}
                </p>
                <p className="m-0 text-xs text-text-muted">
                  {activeConsent.opted_in
                    ? 'You can update your focus tags, note, shared links, or withdraw visibility at any time.'
                    : activeConsent.can_opt_in
                      ? 'Join to connect with peers sharing similar AWS & cloud topics. Email addresses are never shown.'
                      : 'Only confirmed attendees and approved speakers appear on directory cards.'}
                </p>
              </div>
            </div>
            {activeConsent.can_opt_in ? (
              <Button
                variant="outline"
                size="sm"
                onClick={() => setConsentModalOpen(true)}
              >
                {activeConsent.opted_in ? 'Edit visibility' : 'Configure & opt in'}
              </Button>
            ) : null}
          </div>
        </Card>
      ) : null}

      {errorMessage ? (
        <Alert
          tone={errorCode === 'directory_ineligible' || errorCode === 'directory_disabled' ? 'info' : 'destructive'}
          action={
            <div className="flex flex-wrap gap-2">
              {fallbackConsent?.opted_in ? (
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => setWithdrawConfirmOpen(true)}
                >
                  Withdraw my listing
                </Button>
              ) : null}
              <Button variant="outline" size="sm" onClick={() => void loadDirectory()}>
                <RefreshCw className="size-4" aria-hidden="true" />
                Retry
              </Button>
            </div>
          }
        >
          {errorMessage}
        </Alert>
      ) : null}

      {directory ? (
        <>
          <Card>
            <div className="ui-flex ui-flex-col ui-gap-4">
              <div className="directory-filter-bar">
                <TextInput
                  id="dir-search"
                  label="Search members"
                  type="search"
                  value={searchDraft}
                  placeholder="Name, role, company, or note…"
                  onChange={(e) => setSearchDraft(e.target.value)}
                />
                <SelectField
                  id="dir-filter-role"
                  label="Role"
                  value={role}
                  onChange={(e) => updateFilterParam({ role: e.target.value })}
                >
                  <option value="all">All roles ({directory.facets.total_opted_in})</option>
                  <option value="speaker">Speakers ({directory.facets.speaker_count})</option>
                  <option value="attendee">Attendees ({directory.facets.attendee_count})</option>
                </SelectField>
                <SelectField
                  id="dir-filter-experience"
                  label="Cloud experience"
                  value={experience}
                  onChange={(e) => updateFilterParam({ experience: e.target.value })}
                >
                  <option value="all">All levels</option>
                  <option value="lt_1">&lt; 1 year ({directory.facets.exp_lt_1_count})</option>
                  <option value="1_3">1–3 years ({directory.facets.exp_1_3_count})</option>
                  <option value="3_5">3–5 years ({directory.facets.exp_3_5_count})</option>
                  <option value="gt_5">5+ years ({directory.facets.exp_gt_5_count})</option>
                </SelectField>
                <SelectField
                  id="dir-filter-occupation"
                  label="Background"
                  value={occupation}
                  onChange={(e) => updateFilterParam({ occupation: e.target.value })}
                >
                  <option value="all">All backgrounds</option>
                  <option value="working">Working ({directory.facets.working_count})</option>
                  <option value="student">Student ({directory.facets.student_count})</option>
                </SelectField>
              </div>

              {directory.facets.tags.length > 0 ? (
                <div className="flex flex-wrap items-center gap-1.5" role="group" aria-label="Filter by topic tag">
                  <span className="mr-1 text-xs font-medium text-text-muted">Topics:</span>
                  {directory.facets.tags.map((item) => {
                    const selected = activeTag === item.slug;
                    return (
                      <Button
                        key={item.slug}
                        type="button"
                        size="sm"
                        variant={selected ? 'primary' : 'outline'}
                        aria-pressed={selected}
                        onClick={() =>
                          updateFilterParam({ tag: selected ? null : item.slug })
                        }
                      >
                        #{item.label} ({item.count})
                      </Button>
                    );
                  })}
                  {hasActiveFilters ? (
                    <Button
                      type="button"
                      size="sm"
                      variant="secondary"
                      onClick={handleResetFilters}
                    >
                      Clear filters
                    </Button>
                  ) : null}
                </div>
              ) : hasActiveFilters ? (
                <div>
                  <Button
                    type="button"
                    size="sm"
                    variant="secondary"
                    onClick={handleResetFilters}
                  >
                    Clear filters
                  </Button>
                </div>
              ) : null}
            </div>
          </Card>

          {loading ? (
            <div className="directory-grid" role="status" aria-label="Loading networking directory">
              <div className="h-44 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
              <div className="h-44 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
              <div className="h-44 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
            </div>
          ) : directory.data.length === 0 ? (
            <EmptyState
              title={
                hasActiveFilters
                  ? 'No directory members match these filters'
                  : 'No members listed yet'
              }
              description={
                hasActiveFilters
                  ? 'Try clearing one or more filters or broadening your search query.'
                  : 'Opt in above to share your AWS & cloud focus areas with fellow confirmed participants.'
              }
              action={
                hasActiveFilters ? (
                  <Button variant="outline" onClick={handleResetFilters}>
                    Reset filters
                  </Button>
                ) : activeConsent?.can_opt_in && !activeConsent.opted_in ? (
                  <Button onClick={() => setConsentModalOpen(true)}>
                    Join directory
                  </Button>
                ) : null
              }
            />
          ) : (
            <>
              <div className="directory-grid">
                {directory.data.map((member) => (
                  <DirectoryMemberCard
                    key={member.member_id}
                    eventId={directory.event_id}
                    member={member}
                    suggestions={suggestions}
                    onTagClick={(slug) =>
                      updateFilterParam({ tag: activeTag === slug ? null : slug })
                    }
                  />
                ))}
              </div>
              <Pagination
                meta={directory.meta}
                onPageChange={(nextPage) =>
                  updateFilterParam({ page: String(nextPage) })
                }
              />
            </>
          )}

          {activeTag && !directory.facets.tags.some((t) => t.slug === activeTag) ? (
            <p className="m-0 text-xs text-text-muted">
              Active tag filter: #{suggestionLabels.get(activeTag) ?? activeTag}
            </p>
          ) : null}
        </>
      ) : loading ? (
        <div className="directory-grid" role="status" aria-label="Loading networking directory">
          <div className="h-44 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
          <div className="h-44 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
        </div>
      ) : null}

      {eventId && activeConsent ? (
        <DirectoryConsentModal
          open={consentModalOpen}
          onClose={() => setConsentModalOpen(false)}
          eventId={eventId}
          eventTitle={event?.title ?? 'this event'}
          consent={activeConsent}
          suggestions={suggestions}
          onUpdated={(next) => {
            setFallbackConsent(next);
            setStatusNotice(
              next.opted_in
                ? 'Your directory card settings were saved.'
                : 'Your directory listing is turned off.',
            );
            void loadDirectory();
          }}
        />
      ) : null}

      <ConfirmDialog
        open={withdrawConfirmOpen}
        title="Leave the Attendee Networking Directory?"
        description="Your networking card will be hidden immediately from all attendees, speakers, and organizers of this event. You can opt back in at any time while the directory is active."
        confirmLabel="Remove my card"
        busy={withdrawing}
        onCancel={() => setWithdrawConfirmOpen(false)}
        onConfirm={() => void handleConfirmWithdraw()}
      />
    </div>
  );
}

import { useEffect, useId, useLayoutEffect, useRef, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import {
  AdminFilterBar,
  AdminFilterField,
  AdminPage,
  AdminPageHeader,
  AdminTableRegion,
} from '../../components/admin/AdminPage';
import { TopicMergeDialog } from '../../components/admin/TopicMergeDialog';
import { useAdminMobileLayout } from '../../components/admin/useAdminMobileLayout';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge } from '../../components/ui/Card';
import { ConfirmDialog } from '../../components/ui/ConfirmDialog';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { TextareaField } from '../../components/ui/FormFields';
import { Input } from '../../components/ui/Input';
import { Modal } from '../../components/ui/Modal';
import { NativeSelect } from '../../components/ui/NativeSelect';
import { PaginatedList } from '../../components/ui/PaginatedList';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '../../components/ui/shadcn/table';
import {
  listAdminEventsSummary,
  listAdminTopicRequests,
  listAdminTopicSpeakerInterests,
  moderateAdminTopicRequest,
} from '../../lib/api';
import { ApiError } from '../../lib/apiError';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { hasMinSearchTermLength } from '../../lib/search';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type {
  AdminEventSummaryView,
  AdminTopicSpeakerInterestView,
  ListResponse,
  TopicRequestStatus,
  TopicRequestView,
} from '../../types/api';

const STATUS_LABELS = {
  open: 'Open voting',
  accepted_for_cfp: 'Open for CFP',
  scheduled: 'Scheduled',
  archived: 'Archived',
  withdrawn: 'Withdrawn',
} satisfies Record<TopicRequestStatus, string>;

const FILTER_STATUSES: TopicRequestStatus[] = [
  'open',
  'accepted_for_cfp',
  'scheduled',
  'archived',
  'withdrawn',
];

const MODERATABLE_STATUSES: TopicRequestStatus[] = [
  'open',
  'accepted_for_cfp',
  'scheduled',
  'archived',
];

const PAGE_SIZE = 25;

type TopicListState =
  | { key: string; result: ListResponse<TopicRequestView>; error?: never }
  | { key: string; error: string; result?: never };

type StatusChange = { topic: TopicRequestView; status: TopicRequestStatus };

export function AdminTopicBankPage() {
  useDocumentTitle('Topic bank');
  const mobile = useAdminMobileLayout();
  const [searchParams, setSearchParams] = useSearchParams();
  const listKey = searchParams.toString();
  const rawQuery = searchParams.get('q')?.trim() ?? '';
  const query = hasMinSearchTermLength(rawQuery) ? rawQuery : '';
  const rawStatus = searchParams.get('status') as TopicRequestStatus | null;
  const status = rawStatus && FILTER_STATUSES.includes(rawStatus) ? rawStatus : undefined;
  const sort = searchParams.get('sort') === 'recent' ? 'recent' : 'top';
  const filterCount = Number(Boolean(query)) + Number(Boolean(status)) + Number(sort !== 'top');
  const searchRef = useRef<HTMLFormElement>(null);
  const rawPage = Number(searchParams.get('page'));
  const page = Number.isSafeInteger(rawPage) && rawPage > 0 && rawPage <= 1_000_000 ? rawPage : 1;

  const [listState, setListState] = useState<TopicListState>();
  const [refresh, setRefresh] = useState(0);
  const [statusNotice, setStatusNotice] = useState<string | null>(null);

  const [change, setChange] = useState<StatusChange>();
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string>();

  const [detailsTopic, setDetailsTopic] = useState<TopicRequestView | null>(null);
  const [detailStatus, setDetailStatus] = useState<TopicRequestStatus>('open');
  const [detailEventId, setDetailEventId] = useState('');
  const [detailNote, setDetailNote] = useState('');
  const [detailSaving, setDetailSaving] = useState(false);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [adminEvents, setAdminEvents] = useState<AdminEventSummaryView[]>([]);
  const detailsFormId = useId();

  const [mergeSource, setMergeSource] = useState<TopicRequestView | null>(null);

  const [speakersTopic, setSpeakersTopic] = useState<TopicRequestView | null>(null);
  const [speakerItems, setSpeakerItems] = useState<AdminTopicSpeakerInterestView[]>([]);
  const [speakersLoading, setSpeakersLoading] = useState(false);
  const [speakersError, setSpeakersError] = useState<string | null>(null);
  const [streamRevision, setStreamRevision] = useState(0);
  const loadedRequest = useRef<string | null>(null);
  const loadKey = JSON.stringify([listKey, refresh]);
  const current = listState?.key === listKey ? listState : undefined;

  useLayoutEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    const silent = loadedRequest.current === loadKey;
    if (!silent) loadedRequest.current = null;

    void Promise.resolve().then(async () => {
      if (signal.aborted) return;
      try {
        const result = await listAdminTopicRequests({
          status,
          q: query || undefined,
          sort,
          page,
          page_size: PAGE_SIZE,
          signal,
        });
        if (signal.aborted) return;
        const lastPage = Math.max(1, result.meta.total_pages);
        if (page > lastPage) {
          const next = new URLSearchParams(listKey);
          next.set('page', String(lastPage));
          setSearchParams(next, { replace: true });
          return;
        }
        loadedRequest.current = loadKey;
        setListState({ key: listKey, result });
      } catch (err) {
        if (!signal.aborted && !silent) {
          setListState({ key: listKey, error: getFriendlyErrorMessage(err) });
        }
      }
    });

    return () => controller.abort();
  }, [listKey, loadKey, page, query, setSearchParams, sort, status, streamRevision]);

  const reloadFromStream = () => setStreamRevision((value) => value + 1);
  useEventStream({
    module: 'realtime.community',
    topics: ['public:topics'],
    onEvent: reloadFromStream,
    onResync: reloadFromStream,
  });

  useEffect(() => {
    if (!detailsTopic) return;
    const controller = new AbortController();
    void listAdminEventsSummary(controller.signal)
      .then((res) => {
        if (!controller.signal.aborted && Array.isArray(res?.data)) {
          setAdminEvents(res.data);
        }
      })
      .catch(() => {
        // Non-blocking: admin can still update status or moderation note even if event list fails.
      });
    return () => controller.abort();
  }, [detailsTopic]);

  useEffect(() => {
    if (!speakersTopic) return;
    const controller = new AbortController();
    void listAdminTopicSpeakerInterests(speakersTopic.id, controller.signal)
      .then((res) => {
        if (!controller.signal.aborted) {
          setSpeakerItems(res.items ?? []);
        }
      })
      .catch((err: unknown) => {
        if (!controller.signal.aborted) {
          setSpeakersError(getFriendlyErrorMessage(err));
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) setSpeakersLoading(false);
      });
    return () => controller.abort();
  }, [speakersTopic]);

  function updateParam(key: string, value: string) {
    const next = new URLSearchParams(searchParams);
    if (key !== 'page') next.delete('page');
    if (value) next.set(key, value);
    else next.delete(key);
    if (next.toString() !== searchParams.toString()) setSearchParams(next);
  }

  function clearFilters() {
    searchRef.current?.reset();
    const next = new URLSearchParams(searchParams);
    for (const key of ['q', 'status', 'sort', 'page']) next.delete(key);
    if (next.toString() !== searchParams.toString()) setSearchParams(next);
  }

  function handleSearch(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const value = String(new FormData(event.currentTarget).get('q') ?? '').trim();
    if (!value || hasMinSearchTermLength(value)) updateParam('q', value);
  }

  function closeConfirm() {
    setChange(undefined);
    setSaveError(undefined);
  }

  async function confirmStatus() {
    if (!change || saving) return;
    setSaving(true);
    setSaveError(undefined);
    try {
      await moderateAdminTopicRequest(change.topic.id, { status: change.status });
      closeConfirm();
      setRefresh((value) => value + 1);
    } catch (err) {
      setSaveError(
        err instanceof ApiError && err.description
          ? err.description
          : getFriendlyErrorMessage(err),
      );
    } finally {
      setSaving(false);
    }
  }

  function openDetailsDialog(topic: TopicRequestView) {
    setDetailsTopic(topic);
    setDetailStatus(topic.status === 'withdrawn' ? 'open' : topic.status);
    setDetailEventId(topic.target_event?.id ?? '');
    setDetailNote(topic.moderation_note ?? '');
    setDetailError(null);
  }

  async function handleSaveDetails(event: FormEvent) {
    event.preventDefault();
    if (!detailsTopic || detailSaving) return;
    const cleanNote = detailNote.trim();
    if (cleanNote.length > 500) {
      setDetailError('Moderation note must be 500 characters or fewer.');
      return;
    }
    setDetailSaving(true);
    setDetailError(null);
    try {
      await moderateAdminTopicRequest(detailsTopic.id, {
        status: detailStatus,
        target_event_id: detailEventId || null,
        moderation_note: cleanNote || null,
      });
      setDetailsTopic(null);
      setStatusNotice('Topic moderation details saved.');
      setRefresh((value) => value + 1);
    } catch (err) {
      setDetailError(
        err instanceof ApiError && err.description
          ? err.description
          : getFriendlyErrorMessage(err),
      );
    } finally {
      setDetailSaving(false);
    }
  }

  const allLoadedTopics = current?.result?.data ?? [];

  const rows = allLoadedTopics.map((topic) => {
    const isLockedTopic = Boolean(topic.merged_into_topic) || topic.status === 'withdrawn';
    const title = (
      <div className="ui-flex-col ui-gap-1">
        <Link
          to={'/topic-bank?topic_id=' + encodeURIComponent(topic.id)}
          className="font-medium underline underline-offset-4"
        >
          {topic.title}
        </Link>
        {topic.merged_into_topic ? (
          <span className="text-xs text-text-muted">
            Merged into{' '}
            <Link
              to={'/topic-bank/' + encodeURIComponent(topic.merged_into_topic.id)}
              className="underline underline-offset-4"
            >
              {topic.merged_into_topic.title}
            </Link>
          </span>
        ) : null}
        {topic.moderation_note ? (
          <span className="text-xs text-text-subtle">Note: {topic.moderation_note}</span>
        ) : null}
      </div>
    );
    const statusBadge = (
      <Badge tone={topic.status === 'accepted_for_cfp' ? 'ink' : 'outline'}>
        {STATUS_LABELS[topic.status]}
      </Badge>
    );
    const createdAt = (
      <time dateTime={topic.created_at}>{formatEventDateTime(topic.created_at)}</time>
    );
    const targetEvent = topic.target_event ? (
      <Link
        to={'/admin/events/' + encodeURIComponent(topic.target_event.id)}
        className="underline underline-offset-4"
      >
        {topic.target_event.title}
      </Link>
    ) : (
      '—'
    );
    const author = (
      <Link
        to={'/admin/users/' + encodeURIComponent(topic.author.id)}
        className="wrap-anywhere underline underline-offset-4"
      >
        {topic.author.name}
      </Link>
    );
    const actions = (
      <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
        <NativeSelect
          aria-label={'Change status for ' + topic.title}
          value={topic.status}
          disabled={isLockedTopic}
          onChange={(event) =>
            setChange({ topic, status: event.target.value as TopicRequestStatus })
          }
        >
          {topic.status === 'withdrawn' ? (
            <option value="withdrawn">{STATUS_LABELS.withdrawn}</option>
          ) : null}
          {MODERATABLE_STATUSES.map((s) => (
            <option key={s} value={s}>
              {STATUS_LABELS[s]}
            </option>
          ))}
        </NativeSelect>
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={isLockedTopic}
          onClick={() => openDetailsDialog(topic)}
        >
          Details
        </Button>
        <Button
          type="button"
          size="sm"
          variant="outline"
          onClick={() => {
            setSpeakerItems([]);
            setSpeakersError(null);
            setSpeakersLoading(true);
            setSpeakersTopic(topic);
          }}
        >
          Speakers ({topic.speaker_interest_count})
        </Button>
        {!isLockedTopic ? (
          <Button
            type="button"
            size="sm"
            variant="outline"
            onClick={() => setMergeSource(topic)}
          >
            Merge
          </Button>
        ) : null}
      </div>
    );
    return mobile ? (
      <li
        key={topic.id}
        className="border-x-0 border-t-0 border-b border-solid border-border-hairline px-3 py-2 last:border-b-0"
      >
        <div className="ui-flex ui-flex-wrap ui-items-baseline ui-justify-between ui-gap-2">
          {title}
          {statusBadge}
        </div>
        <div className="pt-1 text-xs text-text-muted">
          {author} · Votes: {topic.vote_count} · Speakers: {topic.speaker_interest_count}
        </div>
        <details>
          <summary className="min-h-7 cursor-pointer text-xs font-medium outline-none focus-visible:shadow-focus">
            Details and status
          </summary>
          <div className="ui-flex-col ui-gap-2 text-xs text-text-muted">
            <span>
              {createdAt} · Target event: {targetEvent}
            </span>
            {actions}
          </div>
        </details>
      </li>
    ) : (
      <TableRow key={topic.id}>
        <TableCell className="min-w-36 whitespace-normal break-words">{title}</TableCell>
        <TableCell className="whitespace-normal break-words">{author}</TableCell>
        <TableCell className="tabular-nums">{topic.vote_count}</TableCell>
        <TableCell>{statusBadge}</TableCell>
        <TableCell className="tabular-nums">{createdAt}</TableCell>
        <TableCell className="whitespace-normal break-words">{targetEvent}</TableCell>
        <TableCell>{actions}</TableCell>
      </TableRow>
    );
  });

  return (
    <AdminPage>
      <AdminPageHeader
        title="Topic bank"
        description="Review community topic requests, update status or linked events, inspect speaker interest, and merge duplicates."
        actions={
          <Button asChild variant="outline">
            <Link to="/topic-bank">View public topic bank</Link>
          </Button>
        }
      />

      {statusNotice ? (
        <div role="status" aria-live="polite" className="ui-mb-3">
          <Alert tone="success">{statusNotice}</Alert>
        </div>
      ) : null}

      <search>
        <form ref={searchRef} onSubmit={handleSearch}>
          <AdminFilterBar gridClassName="xl:grid-cols-3">
            <AdminFilterField label="Search topic titles" htmlFor="admin-topic-search">
              <div className="ui-flex ui-gap-2">
                <Input
                  id="admin-topic-search"
                  name="q"
                  type="search"
                  key={query}
                  defaultValue={query}
                  minLength={2}
                  maxLength={100}
                />
                <Button type="submit" variant="outline">
                  Search
                </Button>
              </div>
            </AdminFilterField>
            <AdminFilterField label="Status" htmlFor="admin-topic-status">
              <NativeSelect
                id="admin-topic-status"
                value={status ?? ''}
                onChange={(event) => updateParam('status', event.target.value)}
              >
                <option value="">All statuses</option>
                {FILTER_STATUSES.map((s) => (
                  <option key={s} value={s}>
                    {STATUS_LABELS[s]}
                  </option>
                ))}
              </NativeSelect>
            </AdminFilterField>
            <AdminFilterField label="Sort by" htmlFor="admin-topic-sort">
              <NativeSelect
                id="admin-topic-sort"
                value={sort}
                onChange={(event) => updateParam('sort', event.target.value === 'top' ? '' : event.target.value)}
              >
                <option value="top">Most voted</option>
                <option value="recent">Newest first</option>
              </NativeSelect>
            </AdminFilterField>
          </AdminFilterBar>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 pt-2">
            <span role="status" className="text-sm text-text-muted">{filterCount} {filterCount === 1 ? "filter" : "filters"} applied</span>
            <Button type="button" variant="secondary" size="sm" onClick={clearFilters}>
              Clear filters
            </Button>
          </div>
        </form>
      </search>

      <PaginatedList
        meta={current?.result?.meta}
        onPageChange={(next) => updateParam('page', String(next))}
      >
        {!current ? <LoadingState label="Loading topic requests…" /> : null}
        {current?.error ? (
          <Alert
            tone="destructive"
            title="Could not load topic requests"
            action={
              <Button
                type="button"
                variant="secondary"
                size="sm"
                onClick={() => setRefresh((value) => value + 1)}
              >
                Try again
              </Button>
            }
          >
            {current.error}
          </Alert>
        ) : null}
        {rows?.length === 0 ? (
          <EmptyState
            title="No matching topic requests"
          />
        ) : null}
        {current?.result && rows?.length ? (
          <>
            {mobile ? (
              <ul
                role="list"
                aria-label="Topic requests"
                className="ui-m-0 list-none rounded-md border border-solid border-border-hairline bg-surface-base p-0"
              >
                {rows}
              </ul>
            ) : (
              <AdminTableRegion label="Topic requests">
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>Topic</TableHead>
                      <TableHead>Author</TableHead>
                      <TableHead>Votes</TableHead>
                      <TableHead>Status</TableHead>
                      <TableHead>Created</TableHead>
                      <TableHead>Target event</TableHead>
                      <TableHead>Moderation</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>{rows}</TableBody>
                </Table>
              </AdminTableRegion>
            )}
          </>
        ) : null}
      </PaginatedList>

      <ConfirmDialog
        open={Boolean(change)}
        title="Change topic status?"
        confirmLabel="Change status"
        busy={saving}
        description={
          change ? (
            <>
              <p className="ui-m-0">
                Change <strong>{change.topic.title}</strong> from{' '}
                {STATUS_LABELS[change.topic.status]} to {STATUS_LABELS[change.status]}.
              </p>
              {saveError ? (
                <Alert tone="destructive" className="ui-mt-3">
                  {saveError}
                </Alert>
              ) : null}
            </>
          ) : null
        }
        onConfirm={() => void confirmStatus()}
        onCancel={closeConfirm}
      />

      <Modal
        open={Boolean(detailsTopic)}
        title="Moderate topic details"
        onClose={() => {
          if (!detailSaving) setDetailsTopic(null);
        }}
        footer={
          <>
            <Button
              type="button"
              variant="secondary"
              disabled={detailSaving}
              onClick={() => setDetailsTopic(null)}
            >
              Cancel
            </Button>
            <Button type="submit" form={detailsFormId} loading={detailSaving}>
              Save moderation
            </Button>
          </>
        }
      >
        {detailsTopic ? (
          <form
            id={detailsFormId}
            className="ui-flex-col ui-gap-4"
            onSubmit={handleSaveDetails}
            noValidate
          >
            {detailError ? <Alert tone="destructive">{detailError}</Alert> : null}
            <div className="ui-flex-col ui-gap-1">
              <label htmlFor={`${detailsFormId}-status`} className="text-sm font-medium text-text-strong">
                Status
              </label>
              <NativeSelect
                id={`${detailsFormId}-status`}
                value={detailStatus}
                onChange={(e) => setDetailStatus(e.target.value as TopicRequestStatus)}
              >
                {MODERATABLE_STATUSES.map((s) => (
                  <option key={s} value={s}>
                    {STATUS_LABELS[s]}
                  </option>
                ))}
              </NativeSelect>
            </div>

            <div className="ui-flex-col ui-gap-1">
              <label htmlFor={`${detailsFormId}-event`} className="text-sm font-medium text-text-strong">
                Target event (optional)
              </label>
              <NativeSelect
                id={`${detailsFormId}-event`}
                value={detailEventId}
                onChange={(e) => setDetailEventId(e.target.value)}
              >
                <option value="">No target event</option>
                {detailsTopic.target_event &&
                !adminEvents.some((ev) => ev.id === detailsTopic.target_event?.id) ? (
                  <option value={detailsTopic.target_event.id}>
                    {detailsTopic.target_event.title}
                  </option>
                ) : null}
                {adminEvents.map((ev) => (
                  <option key={ev.id} value={ev.id}>
                    {ev.title} ({ev.status})
                  </option>
                ))}
              </NativeSelect>
            </div>

            <TextareaField
              id={`${detailsFormId}-note`}
              label="Moderation note (optional)"
              rows={3}
              maxLength={500}
              placeholder="Visible on the public topic card to guide speakers or attendees."
              value={detailNote}
              onChange={(e) => {
                setDetailNote(e.target.value);
                setDetailError(null);
              }}
            />
          </form>
        ) : null}
      </Modal>

      <Modal
        open={Boolean(speakersTopic)}
        title={speakersTopic ? `Interested speakers: ${speakersTopic.title}` : 'Interested speakers'}
        onClose={() => setSpeakersTopic(null)}
        footer={
          <Button type="button" variant="secondary" onClick={() => setSpeakersTopic(null)}>
            Close
          </Button>
        }
      >
        {speakersLoading ? (
          <LoadingState label="Loading interested speakers..." />
        ) : speakersError ? (
          <Alert tone="destructive">{speakersError}</Alert>
        ) : speakerItems.length === 0 ? (
          <p className="ui-m-0 text-sm text-text-muted">
            No speakers have expressed interest in this topic yet.
          </p>
        ) : (
          <ul className="ui-m-0 flex flex-col gap-3 list-none p-0">
            {speakerItems.map((speaker) => (
              <li
                key={speaker.user_id}
                className="rounded-md border border-solid border-border-hairline p-3"
              >
                <div className="ui-flex ui-flex-wrap ui-items-baseline ui-justify-between gap-2">
                  <Link
                    to={`/admin/users/${encodeURIComponent(speaker.user_id)}`}
                    className="font-medium underline underline-offset-4"
                  >
                    {speaker.name}
                  </Link>
                  <time dateTime={speaker.updated_at} className="text-xs text-text-subtle">
                    {formatEventDateTime(speaker.updated_at)}
                  </time>
                </div>
                {speaker.note ? (
                  <p className="ui-m-0 mt-2 text-sm text-text-muted">{speaker.note}</p>
                ) : (
                  <p className="ui-m-0 mt-1 text-xs text-text-subtle">No pitch note provided.</p>
                )}
              </li>
            ))}
          </ul>
        )}
      </Modal>

      <TopicMergeDialog
        sourceTopic={mergeSource}
        candidates={allLoadedTopics}
        onClose={() => setMergeSource(null)}
        onMerged={(result) => {
          setMergeSource(null);
          setStatusNotice(
            `Merged "${result.source.title}" into "${result.target.title}" (+${result.merged_votes} votes, +${result.merged_speaker_interests} speakers, ${result.repointed_submissions} proposals).`,
          );
          setRefresh((value) => value + 1);
        }}
      />
    </AdminPage>
  );
}

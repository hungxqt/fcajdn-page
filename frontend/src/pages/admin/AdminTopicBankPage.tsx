import { useEffect, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import {
  AdminFilterBar,
  AdminFilterField,
  AdminPage,
  AdminPageHeader,
  AdminTableRegion,
} from '../../components/admin/AdminPage';
import { useAdminMobileLayout } from '../../components/admin/useAdminMobileLayout';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge } from '../../components/ui/Card';
import { ConfirmDialog } from '../../components/ui/ConfirmDialog';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Input } from '../../components/ui/Input';
import { NativeSelect } from '../../components/ui/NativeSelect';
import { PaginatedList } from '../../components/ui/PaginatedList';
import {
  Table, TableBody, TableCell, TableHead, TableHeader, TableRow,
} from '../../components/ui/shadcn/table';
import { listAdminTopicRequests, moderateAdminTopicRequest } from '../../lib/api';
import { ApiError } from '../../lib/apiError';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { ListResponse, TopicRequestStatus, TopicRequestView } from '../../types/api';

const STATUS_LABELS = {
  open: 'Open voting',
  accepted_for_cfp: 'Open for CFP',
  scheduled: 'Scheduled',
  archived: 'Archived',
} satisfies Record<TopicRequestStatus, string>;

const statuses = Object.keys(STATUS_LABELS) as TopicRequestStatus[];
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
  const query = searchParams.get('q') ?? '';
  const rawStatus = searchParams.get('status') as TopicRequestStatus | null;
  const status = rawStatus && statuses.includes(rawStatus) ? rawStatus : undefined;
  const sort = searchParams.get('sort') === 'recent' ? 'recent' : 'top';
  const rawPage = Number(searchParams.get('page'));
  const page = Number.isSafeInteger(rawPage) && rawPage > 0 && rawPage <= 1_000_000 ? rawPage : 1;

  const [listState, setListState] = useState<TopicListState>();
  const [refresh, setRefresh] = useState(0);
  const [change, setChange] = useState<StatusChange>();
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string>();
  const current = listState?.key === listKey ? listState : undefined;

  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    void listAdminTopicRequests({ status, q: query || undefined, sort, page, page_size: PAGE_SIZE, signal })
      .then((result) => {
        if (signal.aborted) return;
        const lastPage = Math.max(1, result.meta.total_pages);
        if (page > lastPage) {
          const next = new URLSearchParams(listKey);
          next.set('page', String(lastPage));
          setSearchParams(next, { replace: true });
          return;
        }
        setListState({ key: listKey, result });
      })
      .catch((err: unknown) => {
        if (!signal.aborted) setListState({ key: listKey, error: getFriendlyErrorMessage(err) });
      });
    return () => controller.abort();
  }, [listKey, page, query, refresh, setSearchParams, sort, status]);

  function updateParam(key: string, value: string) {
    const next = new URLSearchParams(searchParams);
    if (key !== 'page') next.delete('page');
    if (value) next.set(key, value);
    else next.delete(key);
    setSearchParams(next);
  }

  function handleSearch(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const value = String(new FormData(event.currentTarget).get('q') ?? '').trim();
    updateParam('q', value);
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
      setSaveError(err instanceof ApiError && err.description ? err.description : getFriendlyErrorMessage(err));
    } finally {
      setSaving(false);
    }
  }

  const rows = current?.result?.data.map((topic) => {
    const title = (
      <Link to={'/topic-bank?topic_id=' + encodeURIComponent(topic.id)} className="font-medium underline underline-offset-4">
        {topic.title}
      </Link>
    );
    const statusBadge = (
      <Badge tone={topic.status === 'accepted_for_cfp' ? 'ink' : 'outline'}>
        {STATUS_LABELS[topic.status]}
      </Badge>
    );
    const createdAt = <time dateTime={topic.created_at}>{formatEventDateTime(topic.created_at)}</time>;
    const targetEvent = topic.target_event ? (
      <Link to={'/admin/events/' + encodeURIComponent(topic.target_event.id)} className="underline underline-offset-4">
        {topic.target_event.title}
      </Link>
    ) : '—';
    const author = (
      <Link to={'/admin/users/' + encodeURIComponent(topic.author.id)} className="wrap-anywhere underline underline-offset-4">
        {topic.author.name}
      </Link>
    );
    const actions = (
      <NativeSelect
        aria-label={'Change status for ' + topic.title}
        value={topic.status}
        onChange={(event) => setChange({ topic, status: event.target.value as TopicRequestStatus })}
      >
        {statuses.map((status) => <option key={status} value={status}>{STATUS_LABELS[status]}</option>)}
      </NativeSelect>
    );
    return mobile ? (
      <li key={topic.id} className="border-x-0 border-t-0 border-b border-solid border-border-hairline px-3 py-2 last:border-b-0">
        <div className="ui-flex ui-flex-wrap ui-items-baseline ui-justify-between ui-gap-2">
          {title}
          {statusBadge}
        </div>
        <div className="pt-1 text-xs text-text-muted">{author} · Votes: {topic.vote_count}</div>
        <details>
          <summary className="min-h-7 cursor-pointer text-xs font-medium outline-none focus-visible:shadow-focus">
            Details and status
          </summary>
          <div className="ui-flex-col ui-gap-2 text-xs text-text-muted">
            <span>{createdAt} · Target event: {targetEvent}</span>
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
        description="Review community topic requests and update their status."
        actions={
          <Button asChild variant="outline"><Link to="/topic-bank">View public topic bank</Link></Button>
        }
      />
      <form onSubmit={handleSearch}>
        <AdminFilterBar gridClassName="xl:grid-cols-3">
          <AdminFilterField label="Search topic titles" htmlFor="admin-topic-search">
            <div className="ui-flex ui-gap-2">
              <Input id="admin-topic-search" name="q" type="search" key={query} defaultValue={query} minLength={2} maxLength={100} />
              <Button type="submit" variant="outline">Search</Button>
            </div>
          </AdminFilterField>
          <AdminFilterField label="Status" htmlFor="admin-topic-status">
            <NativeSelect id="admin-topic-status" value={status ?? ''} onChange={(event) => updateParam('status', event.target.value)}>
              <option value="">All statuses</option>
              {statuses.map((status) => <option key={status} value={status}>{STATUS_LABELS[status]}</option>)}
            </NativeSelect>
          </AdminFilterField>
          <AdminFilterField label="Sort by" htmlFor="admin-topic-sort">
            <NativeSelect id="admin-topic-sort" value={sort} onChange={(event) => updateParam('sort', event.target.value)}>
              <option value="top">Most voted</option>
              <option value="recent">Newest first</option>
            </NativeSelect>
          </AdminFilterField>
        </AdminFilterBar>
      </form>

      <PaginatedList meta={current?.result?.meta} onPageChange={(next) => updateParam('page', String(next))}>
        {!current ? <LoadingState label="Loading topic requests…" /> : null}
        {current?.error ? (
          <Alert
            tone="destructive"
            title="Could not load topic requests"
            action={
              <Button variant="secondary" size="sm" onClick={() => setRefresh((value) => value + 1)}>Try again</Button>
            }
          >
            {current.error}
          </Alert>
        ) : null}
        {rows?.length === 0 ? (
          <EmptyState
            title="No matching topic requests"
            action={(status || query) ? (
              <Button variant="outline" onClick={() => setSearchParams(sort === 'recent' ? { sort } : {})}>
                Clear filters
              </Button>
            ) : undefined}
          />
        ) : null}
        {current?.result && rows?.length ? (
          <>
            {mobile ? (
              <ul role="list" aria-label="Topic requests" className="ui-m-0 list-none rounded-md border border-solid border-border-hairline bg-surface-base p-0">{rows}</ul>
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
        description={change ? (
          <>
            <p className="ui-m-0">
              Change <strong>{change.topic.title}</strong> from {STATUS_LABELS[change.topic.status]} to {STATUS_LABELS[change.status]}.
            </p>
            {saveError ? <Alert tone="destructive" className="ui-mt-3">{saveError}</Alert> : null}
          </>
        ) : null}
        confirmLabel="Change status"
        destructive={change?.status === 'archived'}
        busy={saving}
        onConfirm={() => void confirmStatus()}
        onCancel={closeConfirm}
      />
    </AdminPage>
  );
}

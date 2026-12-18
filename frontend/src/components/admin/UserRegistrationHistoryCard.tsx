import { useEffect, useId, useState } from "react";
import { Link } from "react-router-dom";
import { apiFetch } from "../../lib/api";
import { getFriendlyErrorMessage } from "../../lib/errors";
import {
  eventStatusLabel,
  formatDateRange,
  formatEventDateTime,
  registrationStatusLabel,
} from "../../lib/format";
import type {
  UserRegistrationHistoryItemView,
  UserRegistrationHistoryResponse,
} from "../../types/api";
import { Alert } from "../ui/Alert";
import { Button } from "../ui/Button";
import { Card } from "../ui/Card";
import { EmptyState, LoadingState } from "../ui/Feedback";
import { PaginatedList } from "../ui/PaginatedList";
import { StatusBadge } from "../ui/status-badge";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../ui/shadcn/table";
import { AdminTableRegion } from "./AdminPage";
import { useAdminMobileLayout } from "./useAdminMobileLayout";

const PAGE_SIZE = 20;
const REASON_PREVIEW_LENGTH = 160;
const REASON_PREVIEW_LINES = 3;

function RegistrationReason({ reason }: { reason: string | null }) {
  const reasonId = useId();
  const [expanded, setExpanded] = useState(false);

  if (!reason) return <span className="text-text-muted">No reason saved</span>;

  const lines = reason.split("\n", REASON_PREVIEW_LINES + 1);
  const previewCharacters = Array.from(lines.slice(0, REASON_PREVIEW_LINES).join("\n"));
  const hasMore =
    lines.length > REASON_PREVIEW_LINES || previewCharacters.length > REASON_PREVIEW_LENGTH;
  const preview = previewCharacters.slice(0, REASON_PREVIEW_LENGTH).join("").trimEnd();

  return (
    <div>
      <p id={reasonId} className="ui-m-0 whitespace-pre-wrap wrap-anywhere">
        {hasMore && !expanded ? `${preview}…` : reason}
      </p>
      {hasMore ? (
        <Button
          size="sm"
          variant="outline"
          className="mt-2 pointer-coarse:h-control-lg"
          aria-expanded={expanded}
          aria-controls={reasonId}
          onClick={() => setExpanded((open) => !open)}
        >
          {expanded ? "Show less" : "Show full reason"}
        </Button>
      ) : null}
    </div>
  );
}

function RegistrationEvent({ event }: { event: UserRegistrationHistoryItemView["event"] }) {
  return (
    <>
      <Link
        className="inline-flex min-h-control-sm max-w-full items-center rounded-sm wrap-anywhere font-medium underline underline-offset-4 hover:text-text-muted active:text-text-strong focus-visible:shadow-focus focus-visible:outline-hidden pointer-coarse:min-h-control-lg"
        to={`/admin/events/${encodeURIComponent(event.id)}`}
      >
        {event.title}
      </Link>
      <p className="ui-m-0 text-sm text-text-muted">{eventStatusLabel(event.status)}</p>
      <p className="ui-m-0 font-mono text-sm text-text-muted tabular-nums">
        {formatDateRange(event.starts_at, event.ends_at)}
      </p>
    </>
  );
}

function AppliedTime({ appliedAt }: { appliedAt: string }) {
  return (
    <time dateTime={appliedAt} className="font-mono text-sm text-text-muted tabular-nums">
      {formatEventDateTime(appliedAt)}
    </time>
  );
}

function ApplicationLink({ registrationId }: { registrationId: string }) {
  return (
    <Button asChild size="sm" variant="outline" className="whitespace-nowrap pointer-coarse:h-control-lg">
      <Link to={`/admin/registrations/${encodeURIComponent(registrationId)}`}>
        View application
      </Link>
    </Button>
  );
}

export function UserRegistrationHistoryCard({
  userId,
  registrationCount,
}: {
  userId: string;
  registrationCount: number;
}) {
  const headingId = useId();
  return (
    <Card compact role="region" aria-labelledby={headingId}>
      <h2 id={headingId} className="ui-m-0 ui-mb-2 text-lg font-semibold leading-heading text-text-strong">
        Registration history
      </h2>
      <RegistrationHistory key={userId} userId={userId} registrationCount={registrationCount} />
    </Card>
  );
}

function RegistrationHistory({
  userId,
  registrationCount,
}: {
  userId: string;
  registrationCount: number;
}) {
  const mobile = useAdminMobileLayout();
  const [page, setPage] = useState(1);
  const [retryCount, setRetryCount] = useState(0);
  const [list, setList] = useState<UserRegistrationHistoryResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;

    async function loadRegistrations() {
      if (signal.aborted) return;
      setLoading(true);
      setError(null);

      try {
        const response = await apiFetch<UserRegistrationHistoryResponse>(
          `/api/v1/admin/users/${encodeURIComponent(userId)}/registrations`,
          { query: { page, page_size: PAGE_SIZE }, signal },
        );
        if (signal.aborted) return;

        const lastPage = Math.max(1, response.meta.total_pages);
        if (page > lastPage) {
          setPage(lastPage);
          return;
        }

        setList(response);
        setLoading(false);
      } catch (err) {
        if (signal.aborted) return;
        setList(null);
        setError(getFriendlyErrorMessage(err));
        setLoading(false);
      }
    }

    void Promise.resolve().then(loadRegistrations);
    return () => controller.abort();
  }, [userId, page, registrationCount, retryCount]);

  if (error) {
    return (
      <Alert
        tone="destructive"
        title="Could not load registration history"
        action={
          <Button
            size="sm"
            variant="secondary"
            className="pointer-coarse:h-control-lg"
            onClick={() => setRetryCount((count) => count + 1)}
          >
            Try again
          </Button>
        }
      >
        {error}
      </Alert>
    );
  }

  return (
    <>
      {loading && list?.data.length ? (
        <span role="status" className="sr-only">Loading registration history...</span>
      ) : loading ? (
        <LoadingState label="Loading registration history..." />
      ) : null}
      {list?.data.length ? (
        <div aria-busy={loading}>
          <PaginatedList
            meta={list.meta}
            onPageChange={setPage}
            buttonSize={mobile ? "lg" : "sm"}
          >
            {mobile ? (
              <ul
                role="list"
                aria-label="Registration records"
                className="ui-m-0 list-none space-y-2 p-0 text-sm"
              >
                {list.data.map((row) => (
                  <li key={row.registration_id} className="min-w-0 rounded-md border border-solid border-border-hairline p-4">
                    <RegistrationEvent event={row.event} />
                    <dl className="ui-m-0 ui-flex-col ui-gap-2 pt-3">
                      <div>
                        <dt className="text-text-muted">Applied at</dt>
                        <dd className="ui-m-0"><AppliedTime appliedAt={row.applied_at} /></dd>
                      </div>
                      <div>
                        <dt className="text-text-muted">Status</dt>
                        <dd className="ui-m-0">
                          <StatusBadge status={row.status} label={registrationStatusLabel(row.status)} />
                        </dd>
                      </div>
                      <div>
                        <dt className="font-medium">Reason for attending</dt>
                        <dd className="ui-m-0"><RegistrationReason reason={row.reason} /></dd>
                      </div>
                    </dl>
                    {row.can_view_application === true ? (
                      <div className="pt-3">
                        <ApplicationLink registrationId={row.registration_id} />
                      </div>
                    ) : null}
                  </li>
                ))}
              </ul>
            ) : (
              <AdminTableRegion label="Registration records">
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead scope="col">Event</TableHead>
                      <TableHead scope="col">Applied at</TableHead>
                      <TableHead scope="col">Status</TableHead>
                      <TableHead scope="col" className="w-1/3">Reason for attending</TableHead>
                      <TableHead scope="col">Action</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody className="[&_td]:align-top">
                    {list.data.map((row) => (
                      <TableRow key={row.registration_id}>
                        <TableCell><RegistrationEvent event={row.event} /></TableCell>
                        <TableCell><AppliedTime appliedAt={row.applied_at} /></TableCell>
                        <TableCell>
                          <StatusBadge status={row.status} label={registrationStatusLabel(row.status)} />
                        </TableCell>
                        <TableCell><RegistrationReason reason={row.reason} /></TableCell>
                        <TableCell>
                          {row.can_view_application === true ? (
                            <ApplicationLink registrationId={row.registration_id} />
                          ) : "—"}
                        </TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </AdminTableRegion>
            )}
          </PaginatedList>
        </div>
      ) : !loading ? (
        <EmptyState title="No registration history yet" />
      ) : null}
    </>
  );
}

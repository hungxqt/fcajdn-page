import { useEffect, useRef, useState } from "react";
import {
  getContributionOperations,
  getContributionQueue,
  getContributionRuns,
  getNegativeBalances,
} from "../../../lib/contributionsApi";
import { getFriendlyErrorMessage } from "../../../lib/errors";
import { formatEventDateTime } from "../../../lib/format";
import type {
  AdminContributionBulkAwardResultView,
  AdminContributionNegativeBalanceView,
  AdminContributionOperationView,
  AdminContributionQueueView,
  AdminContributionRunView,
  ListResponse,
} from "../../../types/api";
import { Alert } from "../../ui/Alert";
import { Button } from "../../ui/Button";
import { Badge, Card } from "../../ui/Card";
import { NativeSelect } from "../../ui/NativeSelect";
import { PaginatedList } from "../../ui/PaginatedList";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../../ui/shadcn/table";
import { BulkAwardDialog } from "./BulkAwardDialog";
import { OPERATION_TYPE_LABELS, labelOf } from "./contributionLabels";

/** One paged admin list: load per page, with an error and an empty line. */
function usePagedList<T>(
  load: (page: number, signal: AbortSignal) => Promise<ListResponse<T>>,
  filterKey = "",
) {
  const [page, setPage] = useState(1);
  const [data, setData] = useState<ListResponse<T> | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [reload, setReload] = useState(0);
  const loadRef = useRef(load);
  useEffect(() => {
    loadRef.current = load;
  });

  useEffect(() => {
    const controller = new AbortController();
    loadRef.current(page, controller.signal)
      .then((res) => {
        if (controller.signal.aborted) return;
        setData(res);
        setError(null);
      })
      .catch((err) => {
        if (!controller.signal.aborted) setError(getFriendlyErrorMessage(err));
      });
    return () => controller.abort();
  }, [page, reload, filterKey]);

  return { page, setPage, data, error, refresh: () => setReload((n) => n + 1) };
}

export function NegativeBalancesTab({ onOpenMember }: { onOpenMember: (id: string) => void }) {
  const list = usePagedList<AdminContributionNegativeBalanceView>(
    (page, signal) => getNegativeBalances({ page }, signal),
  );
  return (
    <div className="ui-flex-col gap-3">
      <p className="ui-m-0 text-sm text-text-muted">
        Members whose all-time total is below zero after a revoked source. Manual operations never
        leave a negative total.
      </p>
      {list.error ? <Alert tone="destructive">{list.error}</Alert> : null}
      {list.data && list.data.data.length === 0 ? (
        <p className="ui-m-0 text-sm text-text-muted">No member has a negative total.</p>
      ) : null}
      {list.data && list.data.data.length > 0 ? (
        <PaginatedList meta={list.data.meta} onPageChange={list.setPage}>
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Member</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Total</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {list.data.data.map((row) => (
                <TableRow key={row.member.id}>
                  <TableCell>
                    <Button type="button" size="sm" variant="outline" onClick={() => onOpenMember(row.member.id)}>
                      {row.member.name}
                    </Button>
                    <div className="text-xs text-text-muted">{row.email}</div>
                  </TableCell>
                  <TableCell>{row.status}</TableCell>
                  <TableCell className="tabular-nums">{row.total}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </PaginatedList>
      ) : null}
    </div>
  );
}

export function OperationsTab({
  canManage,
  onOpenMember,
}: {
  canManage: boolean;
  onOpenMember: (id: string) => void;
}) {
  const [type, setType] = useState("");
  const [bulkOpen, setBulkOpen] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const list = usePagedList<AdminContributionOperationView>(
    (page, signal) => getContributionOperations({ type, page }, signal),
    type,
  );

  const onBulkDone = (result: AdminContributionBulkAwardResultView) => {
    setBulkOpen(false);
    setNotice(`Awarded ${result.awarded} people, ${result.points} points in total.`);
    list.refresh();
  };

  return (
    <div className="ui-flex-col gap-3">
      <div className="ui-flex ui-flex-wrap ui-items-end ui-justify-between gap-3">
        <div className="ui-flex-col gap-1">
          <label htmlFor="contribution-operations-type" className="text-sm font-medium text-text-strong">
            Operation type
          </label>
          <NativeSelect
            id="contribution-operations-type"
            value={type}
            onChange={(e) => {
              setType(e.target.value);
              list.setPage(1);
            }}
          >
            <option value="">All operations</option>
            {Object.entries(OPERATION_TYPE_LABELS).map(([value, label]) => (
              <option key={value} value={value}>
                {label}
              </option>
            ))}
          </NativeSelect>
        </div>
        {canManage ? (
          <Button type="button" size="sm" onClick={() => setBulkOpen(true)}>
            Bulk award for an event
          </Button>
        ) : null}
      </div>
      {notice ? <Alert tone="success">{notice}</Alert> : null}
      {list.error ? <Alert tone="destructive">{list.error}</Alert> : null}
      {list.data && list.data.data.length === 0 ? (
        <p className="ui-m-0 text-sm text-text-muted">No operations yet.</p>
      ) : null}
      {list.data && list.data.data.length > 0 ? (
        <PaginatedList meta={list.data.meta} onPageChange={list.setPage}>
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Operation</TableHead>
                <TableHead>Member or event</TableHead>
                <TableHead>By</TableHead>
                <TableHead>Internal reason</TableHead>
                <TableHead>Time</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {list.data.data.map((op) => (
                <TableRow key={op.id}>
                  <TableCell>
                    {labelOf(OPERATION_TYPE_LABELS, op.operation_type)}
                    <div className="text-xs text-text-muted">
                      {op.entry_count} entries
                      {op.evidence_count > 0 ? `, ${op.evidence_count} evidence` : ""}
                    </div>
                  </TableCell>
                  <TableCell className="whitespace-normal">
                    {op.member ? (
                      <Button type="button" size="sm" variant="outline" onClick={() => onOpenMember(op.member!.id)}>
                        {op.member.name}
                      </Button>
                    ) : null}
                    {op.event ? <div className="text-xs text-text-muted">{op.event.title}</div> : null}
                  </TableCell>
                  <TableCell>{op.actor.name}</TableCell>
                  <TableCell className="whitespace-normal text-xs">{op.internal_reason}</TableCell>
                  <TableCell className="font-mono text-xs">{formatEventDateTime(op.created_at)}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </PaginatedList>
      ) : null}
      {bulkOpen ? <BulkAwardDialog onClose={() => setBulkOpen(false)} onDone={onBulkDone} /> : null}
    </div>
  );
}

function runTone(status: string): "ink" | "neutral" | "destructive" | "outline" {
  if (status === "completed") return "ink";
  if (status === "failed" || status === "interrupted") return "destructive";
  if (status === "running") return "outline";
  return "neutral";
}

export function RunsTab() {
  const list = usePagedList<AdminContributionRunView>((page, signal) => getContributionRuns({ page }, signal));
  const [queue, setQueue] = useState<AdminContributionQueueView | null>(null);
  const [queueError, setQueueError] = useState<string | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    getContributionQueue(controller.signal)
      .then((res) => setQueue(res))
      .catch((err) => {
        if (!controller.signal.aborted) setQueueError(getFriendlyErrorMessage(err));
      });
    return () => controller.abort();
  }, []);

  return (
    <div className="ui-flex-col gap-4">
      <Card className="ui-flex-col gap-1">
        <h3 className="ui-m-0 text-base font-semibold text-text-strong">Repair queue</h3>
        {queueError ? <Alert tone="destructive">{queueError}</Alert> : null}
        {queue ? (
          <p className="ui-m-0 text-sm text-text-muted">
            {queue.backlog === 0
              ? "Empty. Every hook failure has been repaired."
              : `${queue.backlog} scopes waiting for the next repair run, the oldest since ${formatEventDateTime(queue.oldest_enqueued_at)}.`}
          </p>
        ) : null}
      </Card>
      {list.error ? <Alert tone="destructive">{list.error}</Alert> : null}
      {list.data && list.data.data.length === 0 ? (
        <p className="ui-m-0 text-sm text-text-muted">No backfill or consistency run yet.</p>
      ) : null}
      {list.data && list.data.data.length > 0 ? (
        <PaginatedList meta={list.data.meta} onPageChange={list.setPage}>
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Run</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Started</TableHead>
                <TableHead>Finished</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {list.data.data.map((run) => (
                <TableRow key={run.id}>
                  <TableCell>
                    {run.mode} · {run.scope}
                    <div className="text-xs text-text-muted">{run.triggered_by}</div>
                  </TableCell>
                  <TableCell>
                    <Badge tone={runTone(run.status)}>{run.status}</Badge>
                    {run.error ? <div className="text-xs text-status-error-text">{run.error}</div> : null}
                  </TableCell>
                  <TableCell className="font-mono text-xs">{formatEventDateTime(run.started_at)}</TableCell>
                  <TableCell className="font-mono text-xs">{formatEventDateTime(run.finished_at)}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </PaginatedList>
      ) : null}
    </div>
  );
}

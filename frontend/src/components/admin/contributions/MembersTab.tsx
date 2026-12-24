import { useCallback, useEffect, useState, type FormEvent } from "react";
import {
  contributionEvidenceDownloadUrl,
  getContributionMember,
  getContributionMemberEntries,
  getContributionMemberSources,
  searchContributionMembers,
} from "../../../lib/contributionsApi";
import { getFriendlyErrorMessage } from "../../../lib/errors";
import { formatEventDateTime } from "../../../lib/format";
import type {
  AdminContributionEntryView,
  AdminContributionMemberRowView,
  AdminContributionMemberSummaryView,
  AdminContributionOperationResultView,
  AdminContributionSourceView,
  ListResponse,
} from "../../../types/api";
import { Alert } from "../../ui/Alert";
import { Button } from "../../ui/Button";
import { Badge, Card } from "../../ui/Card";
import { Input } from "../../ui/Input";
import { PaginatedList } from "../../ui/PaginatedList";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../../ui/shadcn/table";
import {
  CONDITION_LABELS,
  ENTRY_TYPE_LABELS,
  KIND_LABELS,
  SOURCE_TYPE_LABELS,
  labelOf,
} from "./contributionLabels";
import { CreditSourceDialog, EntryDialog, ReverseDialog } from "./EntryDialogs";

type Dialog =
  | { type: "record" }
  | { type: "replace"; entry: AdminContributionEntryView }
  | { type: "reverse"; entry: AdminContributionEntryView }
  | { type: "credit"; source: AdminContributionSourceView };

function MemberSearch({ onOpen }: { onOpen: (id: string) => void }) {
  const [query, setQuery] = useState("");
  const [submitted, setSubmitted] = useState<string | null>(null);
  const [page, setPage] = useState(1);
  const [results, setResults] = useState<ListResponse<AdminContributionMemberRowView> | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (submitted === null) return;
    const controller = new AbortController();
    searchContributionMembers({ q: submitted, page }, controller.signal)
      .then((res) => {
        setResults(res);
        setError(null);
      })
      .catch((err) => {
        if (!controller.signal.aborted) setError(getFriendlyErrorMessage(err));
      });
    return () => controller.abort();
  }, [submitted, page]);

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    setPage(1);
    setSubmitted(query.trim());
  };

  return (
    <div className="ui-flex-col gap-3">
      <form role="search" className="ui-flex ui-flex-wrap ui-items-end gap-2" onSubmit={handleSubmit}>
        <div className="ui-flex min-w-0 flex-1 ui-flex-col gap-1">
          <label htmlFor="contribution-member-search" className="text-sm font-medium text-text-strong">
            Find a member
          </label>
          <Input
            id="contribution-member-search"
            type="search"
            placeholder="Name or email"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        </div>
        <Button type="submit">Search</Button>
      </form>
      {error ? <Alert tone="destructive">{error}</Alert> : null}
      {results && results.data.length === 0 ? (
        <p className="ui-m-0 text-sm text-text-muted">No member matches.</p>
      ) : null}
      {results && results.data.length > 0 ? (
        <PaginatedList meta={results.meta} onPageChange={setPage}>
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Member</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Total</TableHead>
                <TableHead>Entries</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {results.data.map((row) => (
                <TableRow key={row.id}>
                  <TableCell>
                    <Button type="button" size="sm" variant="outline" onClick={() => onOpen(row.id)}>
                      {row.name}
                    </Button>
                    <div className="text-xs text-text-muted">{row.email}</div>
                  </TableCell>
                  <TableCell>{row.status}</TableCell>
                  <TableCell className="tabular-nums">{row.total}</TableCell>
                  <TableCell className="tabular-nums">{row.entry_count}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </PaginatedList>
      ) : null}
    </div>
  );
}

function EntryStatus({ entry }: { entry: AdminContributionEntryView }) {
  if (entry.entry_type === "reversal") return <Badge tone="outline">Reversal</Badge>;
  if (entry.reversed_by_entry_id) return <Badge tone="neutral">Reversed</Badge>;
  return <Badge tone="ink">Counted</Badge>;
}

function MemberLedger({
  memberId,
  canManage,
  onBack,
}: {
  memberId: string;
  canManage: boolean;
  onBack: () => void;
}) {
  const [summary, setSummary] = useState<AdminContributionMemberSummaryView | null>(null);
  const [entries, setEntries] = useState<ListResponse<AdminContributionEntryView> | null>(null);
  const [sources, setSources] = useState<AdminContributionSourceView[] | null>(null);
  const [page, setPage] = useState(1);
  const [error, setError] = useState<string | null>(null);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [reload, setReload] = useState(0);

  const refresh = useCallback(() => setReload((n) => n + 1), []);

  useEffect(() => {
    const controller = new AbortController();
    Promise.all([
      getContributionMember(memberId, controller.signal),
      getContributionMemberEntries(memberId, { page }, controller.signal),
      getContributionMemberSources(memberId, {}, controller.signal),
    ])
      .then(([s, e, src]) => {
        setSummary(s);
        setEntries(e);
        setSources(src.data);
        setError(null);
      })
      .catch((err) => {
        if (!controller.signal.aborted) setError(getFriendlyErrorMessage(err));
      });
    return () => controller.abort();
  }, [memberId, page, reload]);

  const done = (message: string) => (result: AdminContributionOperationResultView) => {
    setDialog(null);
    setNotice(
      result.total_after === null ? message : `${message} New all-time total: ${result.total_after}.`,
    );
    refresh();
  };

  const member = summary?.member;

  return (
    <div className="ui-flex-col gap-4">
      <div>
        <Button type="button" size="sm" variant="outline" onClick={onBack}>
          Back to search
        </Button>
      </div>
      {error ? <Alert tone="destructive">{error}</Alert> : null}
      {summary && member ? (
        <Card className="ui-flex-col gap-2">
          <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between gap-3">
            <div className="min-w-0">
              <h2 className="ui-m-0 text-lg font-semibold text-text-strong">{member.name}</h2>
              <p className="ui-m-0 text-sm text-text-muted">{member.email}</p>
              <div className="mt-1 ui-flex ui-flex-wrap gap-1">
                <Badge tone={member.publicly_eligible ? "ink" : "outline"}>
                  {member.publicly_eligible ? "On the public leaderboard" : "Not listed publicly"}
                </Badge>
                {summary.negative ? <Badge tone="destructive">Negative total</Badge> : null}
              </div>
            </div>
            <div className="text-right">
              <div className="font-mono text-2xl font-semibold tabular-nums text-text-strong">
                {summary.total}
              </div>
              <div className="text-xs text-text-muted">all-time points, {summary.entry_count} entries</div>
            </div>
          </div>
          {canManage ? (
            <div>
              <Button type="button" size="sm" onClick={() => setDialog({ type: "record" })}>
                Record contribution
              </Button>
            </div>
          ) : null}
        </Card>
      ) : null}
      {notice ? <Alert tone="success">{notice}</Alert> : null}

      {entries ? (
        <section aria-labelledby="contribution-ledger-heading" className="ui-flex-col gap-2">
          <h3 id="contribution-ledger-heading" className="ui-m-0 text-base font-semibold text-text-strong">
            Ledger
          </h3>
          {entries.data.length === 0 ? (
            <p className="ui-m-0 text-sm text-text-muted">No entries yet.</p>
          ) : (
            <PaginatedList meta={entries.meta} onPageChange={setPage}>
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>Contributed</TableHead>
                    <TableHead>Entry</TableHead>
                    <TableHead>Points</TableHead>
                    <TableHead>Reasons</TableHead>
                    <TableHead>Evidence</TableHead>
                    {canManage ? <TableHead>Actions</TableHead> : null}
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {entries.data.map((entry) => {
                    const active = entry.entry_type !== "reversal" && !entry.reversed_by_entry_id;
                    return (
                      <TableRow key={entry.id}>
                        <TableCell className="font-mono text-xs">{formatEventDateTime(entry.contributed_at)}</TableCell>
                        <TableCell className="whitespace-normal">
                          <span className="ui-flex ui-flex-wrap ui-items-center gap-1">
                            {labelOf(KIND_LABELS, entry.kind)} · {labelOf(ENTRY_TYPE_LABELS, entry.entry_type)}
                            <EntryStatus entry={entry} />
                          </span>
                          {entry.event_title ? (
                            <div className="text-xs text-text-muted">
                              {entry.event_title}
                              {entry.event_exists ? "" : " (deleted)"}
                            </div>
                          ) : null}
                          <div className="text-xs text-text-subtle">
                            {entry.origin}
                            {entry.created_by ? ` by ${entry.created_by.name}` : ""}
                          </div>
                        </TableCell>
                        <TableCell className="tabular-nums">
                          {entry.points > 0 ? `+${entry.points}` : entry.points}
                        </TableCell>
                        <TableCell className="whitespace-normal text-xs">
                          {entry.public_description ? <div>{entry.public_description}</div> : null}
                          {entry.internal_reason ? (
                            <div className="text-text-muted">Internal: {entry.internal_reason}</div>
                          ) : null}
                          {entry.system_reason ? (
                            <div className="text-text-subtle">{entry.system_reason.replace(/_/g, " ")}</div>
                          ) : null}
                        </TableCell>
                        <TableCell className="whitespace-normal text-xs">
                          {entry.evidence.map((ev) =>
                            ev.url ? (
                              <a key={ev.id} href={ev.url} target="_blank" rel="noopener noreferrer" className="block underline">
                                Link
                              </a>
                            ) : (
                              <a key={ev.id} href={contributionEvidenceDownloadUrl(ev.id)} className="block underline">
                                {ev.original_filename ?? "File"}
                              </a>
                            ),
                          )}
                        </TableCell>
                        {canManage ? (
                          <TableCell>
                            {active ? (
                              <span className="ui-flex ui-flex-wrap gap-1">
                                <Button type="button" size="sm" variant="outline" onClick={() => setDialog({ type: "replace", entry })}>
                                  Replace
                                </Button>
                                <Button
                                  type="button"
                                  size="sm"
                                  variant="destructive-outline"
                                  onClick={() => setDialog({ type: "reverse", entry })}
                                >
                                  Reverse
                                </Button>
                              </span>
                            ) : null}
                          </TableCell>
                        ) : null}
                      </TableRow>
                    );
                  })}
                </TableBody>
              </Table>
            </PaginatedList>
          )}
        </section>
      ) : null}

      {sources ? (
        <section aria-labelledby="contribution-sources-heading" className="ui-flex-col gap-2">
          <h3 id="contribution-sources-heading" className="ui-m-0 text-base font-semibold text-text-strong">
            Sources
          </h3>
          {sources.length === 0 ? (
            <p className="ui-m-0 text-sm text-text-muted">No attendance, talks, questions, topics or volunteer tasks.</p>
          ) : (
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>Source</TableHead>
                  <TableHead>Event</TableHead>
                  <TableHead>State</TableHead>
                  {canManage ? <TableHead>Actions</TableHead> : null}
                </TableRow>
              </TableHeader>
              <TableBody>
                {sources.map((source) => (
                  <TableRow key={`${source.source_type}-${source.source_id}`}>
                    <TableCell className="whitespace-normal">
                      {labelOf(SOURCE_TYPE_LABELS, source.source_type)}
                      <div className="text-xs text-text-muted">{labelOf(KIND_LABELS, source.kind)}</div>
                    </TableCell>
                    <TableCell className="whitespace-normal text-xs">{source.event_title ?? "—"}</TableCell>
                    <TableCell className="whitespace-normal">
                      {source.active_award_id ? (
                        <Badge tone="ink">Awarded</Badge>
                      ) : source.entitled ? (
                        <Badge tone="outline">Entitled, not awarded</Badge>
                      ) : (
                        <Badge tone="neutral">{labelOf(CONDITION_LABELS, source.condition)}</Badge>
                      )}
                      {source.sticky ? <div className="text-xs text-text-muted">Changed by an admin</div> : null}
                    </TableCell>
                    {canManage ? (
                      <TableCell>
                        {!source.active_award_id ? (
                          <Button type="button" size="sm" variant="outline" onClick={() => setDialog({ type: "credit", source })}>
                            Credit
                          </Button>
                        ) : null}
                      </TableCell>
                    ) : null}
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </section>
      ) : null}

      {dialog?.type === "record" && member ? (
        <EntryDialog
          memberId={memberId}
          memberName={member.name}
          onClose={() => setDialog(null)}
          onDone={done("Entry saved.")}
        />
      ) : null}
      {dialog?.type === "replace" && member ? (
        <EntryDialog
          memberId={memberId}
          memberName={member.name}
          replacing={dialog.entry}
          onClose={() => setDialog(null)}
          onDone={done("Entry replaced.")}
        />
      ) : null}
      {dialog?.type === "reverse" ? (
        <ReverseDialog entry={dialog.entry} onClose={() => setDialog(null)} onDone={done("Entry reversed.")} />
      ) : null}
      {dialog?.type === "credit" ? (
        <CreditSourceDialog
          memberId={memberId}
          source={dialog.source}
          onClose={() => setDialog(null)}
          onDone={done("Source credited.")}
        />
      ) : null}
    </div>
  );
}

export function MembersTab({
  memberId,
  canManage,
  onOpenMember,
}: {
  memberId: string | null;
  canManage: boolean;
  onOpenMember: (id: string | null) => void;
}) {
  return memberId ? (
    <MemberLedger key={memberId} memberId={memberId} canManage={canManage} onBack={() => onOpenMember(null)} />
  ) : (
    <MemberSearch onOpen={onOpenMember} />
  );
}

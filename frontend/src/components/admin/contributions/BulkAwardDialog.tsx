import { useEffect, useState, type FormEvent } from "react";
import { ApiError } from "../../../lib/api";
import {
  applyBulkAward,
  getBulkCandidates,
  previewBulkAward,
  type ContributionBulkBody,
} from "../../../lib/contributionsApi";
import { getFriendlyErrorMessage } from "../../../lib/errors";
import type {
  AdminContributionBulkAwardResultView,
  AdminContributionBulkCandidateView,
  AdminContributionBulkPreviewView,
} from "../../../types/api";
import { Alert } from "../../ui/Alert";
import { Button } from "../../ui/Button";
import { Badge } from "../../ui/Card";
import { SelectField, TextareaField, TextInput } from "../../ui/FormFields";
import { Modal } from "../../ui/Modal";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../../ui/shadcn/table";
import { ContributionEvidenceField, type EvidenceItem } from "./ContributionEvidenceField";
import { BULK_STATUS_LABELS, KIND_LABELS, MANUAL_KINDS, labelOf } from "./contributionLabels";
import { STEP_UP_HELP, useContributionWrite } from "./useContributionWrite";

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

function PreviewFlags({
  volunteer,
  inactive,
}: {
  volunteer: boolean;
  inactive: boolean;
}) {
  return (
    <span className="ui-flex ui-flex-wrap gap-1">
      {volunteer ? <Badge tone="outline">Has a volunteer award</Badge> : null}
      {inactive ? <Badge tone="destructive">Inactive account</Badge> : null}
    </span>
  );
}

/**
 * Bulk award for one completed event (design 4.7): pick people, preview with the volunteer and
 * inactive flags, then confirm with the preview hash.
 */
export function BulkAwardDialog({
  onClose,
  onDone,
}: {
  onClose: () => void;
  onDone: (result: AdminContributionBulkAwardResultView) => void;
}) {
  const write = useContributionWrite();
  const formId = "contribution-bulk-form";
  const [eventId, setEventId] = useState("");
  const [loadedEventId, setLoadedEventId] = useState<string | null>(null);
  const [role, setRole] = useState("");
  const [candidates, setCandidates] = useState<AdminContributionBulkCandidateView[]>([]);
  const [candidatesError, setCandidatesError] = useState<string | null>(null);
  const [loadingCandidates, setLoadingCandidates] = useState(false);
  // loadingCandidates is set by the handlers that change the request, cleared when it settles.
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [kind, setKind] = useState<string>("organizer_duty");
  const [points, setPoints] = useState("");
  const [description, setDescription] = useState("");
  const [reason, setReason] = useState("");
  const [evidence, setEvidence] = useState<EvidenceItem[]>([]);
  const [preview, setPreview] = useState<AdminContributionBulkPreviewView | null>(null);
  const [previewing, setPreviewing] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    if (!loadedEventId) return;
    const controller = new AbortController();
    getBulkCandidates(loadedEventId, { role: role || undefined, pageSize: 100 }, controller.signal)
      .then((res) => {
        setCandidates(res.data);
        setCandidatesError(null);
      })
      .catch((err) => {
        if (!controller.signal.aborted) setCandidatesError(getFriendlyErrorMessage(err));
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoadingCandidates(false);
      });
    return () => controller.abort();
  }, [loadedEventId, role]);

  const body = (): ContributionBulkBody => ({
    kind,
    points: kind === "special_contribution" ? Number(points) : null,
    member_ids: [...selected],
    public_description: description.trim() || null,
  });

  const runPreview = async () => {
    if (!loadedEventId) return;
    if (selected.size === 0) {
      setProblem("Select at least one person.");
      return;
    }
    if (kind === "special_contribution" && !(Number(points) >= 1 && Number(points) <= 1000)) {
      setProblem("Enter 1 to 1000 points.");
      return;
    }
    setProblem(null);
    setPreviewing(true);
    try {
      setPreview(await previewBulkAward(loadedEventId, body()));
    } catch (err) {
      setProblem(getFriendlyErrorMessage(err));
    } finally {
      setPreviewing(false);
    }
  };

  const handleConfirm = async (e: FormEvent) => {
    e.preventDefault();
    if (!loadedEventId || !preview) return;
    const n = reason.trim().length;
    if (n < 5 || n > 1000) {
      setProblem("Enter an internal reason of 5 to 1000 characters.");
      return;
    }
    setProblem(null);
    const { value: result, error: err } = await write.run((key) =>
      applyBulkAward(loadedEventId, {
        ...body(),
        preview_hash: preview.preview_hash,
        internal_reason: reason.trim(),
        idempotency_key: key,
        evidence: evidence.map((item) => item.input),
      }),
    );
    if (result) {
      onDone(result);
      return;
    }
    // A stale preview comes back with the recomputed one: show it and ask again.
    if (err instanceof ApiError && err.code === "bulk_preview_stale" && err.errors?.preview) {
      setPreview(err.errors.preview as AdminContributionBulkPreviewView);
    }
  };

  const toggle = (id: string) =>
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  return (
    <Modal
      open
      size="xl"
      title="Bulk award for an event"
      onClose={() => {
        if (!write.submitting) onClose();
      }}
      footer={
        <div className="ui-flex ui-flex-wrap ui-justify-end gap-2">
          <Button type="button" variant="secondary" disabled={write.submitting} onClick={onClose}>
            Cancel
          </Button>
          <Button
            type="button"
            variant="outline"
            loading={previewing}
            disabled={!loadedEventId || write.submitting}
            onClick={() => void runPreview()}
          >
            {preview ? "Preview again" : "Preview"}
          </Button>
          <Button type="submit" form={formId} loading={write.submitting} disabled={!preview}>
            Confirm awards
          </Button>
        </div>
      }
    >
      <form id={formId} className="ui-flex-col gap-4" onSubmit={handleConfirm} noValidate>
        <div className="grid gap-3 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-end">
          <TextInput
            id="bulk-event-id"
            label="Event ID"
            className="font-mono"
            autoCapitalize="none"
            spellCheck={false}
            value={eventId}
            hint="A completed event."
            onChange={(e) => setEventId(e.target.value)}
          />
          <Button
            type="button"
            variant="outline"
            disabled={!UUID_RE.test(eventId.trim())}
            onClick={() => {
              setPreview(null);
              setSelected(new Set());
              setCandidatesError(null);
              setLoadingCandidates(true);
              setLoadedEventId(eventId.trim());
            }}
          >
            Load people
          </Button>
        </div>
        {loadedEventId ? (
          <>
            <div className="grid gap-3 sm:grid-cols-3">
              <SelectField
                id="bulk-role"
                label="Role"
                value={role}
                onChange={(e) => {
                  setLoadingCandidates(true);
                  setRole(e.target.value);
                }}
              >
                <option value="">Everyone</option>
                <option value="staff">Staff</option>
                <option value="volunteer">Volunteers</option>
                <option value="speaker">Speakers</option>
                <option value="attendee">Attendees</option>
              </SelectField>
              <SelectField
                id="bulk-kind"
                label="Activity"
                value={kind}
                onChange={(e) => {
                  setKind(e.target.value);
                  setPreview(null);
                }}
              >
                {MANUAL_KINDS.map((k) => (
                  <option key={k} value={k}>
                    {labelOf(KIND_LABELS, k)}
                  </option>
                ))}
              </SelectField>
              {kind === "special_contribution" ? (
                <TextInput
                  id="bulk-points"
                  label="Points each"
                  type="number"
                  inputMode="numeric"
                  value={points}
                  onChange={(e) => {
                    setPoints(e.target.value);
                    setPreview(null);
                  }}
                />
              ) : null}
            </div>
            {candidatesError ? <Alert tone="destructive">{candidatesError}</Alert> : null}
            {loadingCandidates ? (
              <p className="ui-m-0 text-sm text-text-muted" role="status">
                Loading people...
              </p>
            ) : (
              <fieldset className="ui-m-0 border-0 p-0">
                <legend className="mb-2 text-sm font-medium text-text-strong">
                  People ({selected.size} selected)
                </legend>
                <ul className="ui-m-0 max-h-64 list-none space-y-1 overflow-y-auto p-0">
                  {candidates.map((c) => (
                    <li key={c.id} className="ui-flex ui-flex-wrap ui-items-center gap-2 text-sm">
                      <input
                        id={`bulk-candidate-${c.id}`}
                        type="checkbox"
                        checked={selected.has(c.id)}
                        onChange={() => {
                          toggle(c.id);
                          setPreview(null);
                        }}
                      />
                      <label htmlFor={`bulk-candidate-${c.id}`} className="text-text-strong">
                        {c.name}
                      </label>
                      <span className="text-xs text-text-muted">{c.roles.join(", ")}</span>
                      <PreviewFlags volunteer={c.has_volunteer_award} inactive={c.account_inactive} />
                      {c.has_organizer_award ? <Badge tone="neutral">Has an organizer award</Badge> : null}
                    </li>
                  ))}
                  {candidates.length === 0 ? (
                    <li className="text-sm text-text-muted">Nobody matches.</li>
                  ) : null}
                </ul>
              </fieldset>
            )}
            <TextareaField
              id="bulk-description"
              label="Public description (optional)"
              rows={2}
              maxLength={280}
              value={description}
              onChange={(e) => {
                setDescription(e.target.value);
                setPreview(null);
              }}
            />
          </>
        ) : null}

        {preview ? (
          <section aria-labelledby="bulk-preview-heading" className="ui-flex-col gap-2">
            <h3 id="bulk-preview-heading" className="ui-m-0 text-base font-semibold text-text-strong">
              Preview: {preview.totals.will_award} awards, {preview.totals.points} points
            </h3>
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>Person</TableHead>
                  <TableHead>Result</TableHead>
                  <TableHead>Flags</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {preview.members.map((m) => (
                  <TableRow key={m.id}>
                    <TableCell>{m.name ?? m.id}</TableCell>
                    <TableCell>{labelOf(BULK_STATUS_LABELS, m.status)}</TableCell>
                    <TableCell>
                      <PreviewFlags volunteer={m.has_volunteer_award} inactive={m.account_inactive} />
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
            <TextareaField
              id="bulk-reason"
              label="Internal reason"
              rows={3}
              maxLength={1000}
              required
              value={reason}
              disabled={write.submitting}
              hint="Visible only to admins with a contribution role."
              onChange={(e) => setReason(e.target.value)}
            />
            <ContributionEvidenceField value={evidence} onChange={setEvidence} disabled={write.submitting} />
          </section>
        ) : null}
        {problem ? <Alert tone="destructive">{problem}</Alert> : null}
        {write.error ? <Alert tone="destructive">{write.error}</Alert> : null}
        <p className="ui-m-0 text-xs text-text-subtle">{STEP_UP_HELP}</p>
      </form>
      {write.stepUpElement}
    </Modal>
  );
}

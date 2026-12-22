import { useState, type FormEvent } from "react";
import {
  creditContributionSource,
  recordContributionEntry,
  replaceContributionEntry,
  reverseContributionEntry,
  type ContributionEntryBody,
} from "../../../lib/contributionsApi";
import { toDatetimeLocalValue, toIsoUtcOrNull } from "../../../lib/format";
import type {
  AdminContributionEntryView,
  AdminContributionOperationResultView,
  AdminContributionSourceView,
} from "../../../types/api";
import { Alert } from "../../ui/Alert";
import { Button } from "../../ui/Button";
import { SelectField, TextareaField, TextInput } from "../../ui/FormFields";
import { Modal } from "../../ui/Modal";
import { ContributionEvidenceField, type EvidenceItem } from "./ContributionEvidenceField";
import { KIND_LABELS, MANUAL_KINDS, SOURCE_TYPE_LABELS, labelOf } from "./contributionLabels";
import { STEP_UP_HELP, useContributionWrite } from "./useContributionWrite";

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

function reasonProblem(reason: string): string | null {
  const n = reason.trim().length;
  if (n < 5 || n > 1000) return "Enter an internal reason of 5 to 1000 characters.";
  return null;
}

function DialogFooter({
  onCancel,
  submitting,
  submitLabel,
  formId,
}: {
  onCancel: () => void;
  submitting: boolean;
  submitLabel: string;
  formId: string;
}) {
  return (
    <div className="ui-flex ui-flex-wrap ui-justify-end gap-2">
      <Button type="button" variant="secondary" disabled={submitting} onClick={onCancel}>
        Cancel
      </Button>
      <Button type="submit" form={formId} loading={submitting}>
        {submitLabel}
      </Button>
    </div>
  );
}

function WriteError({ error }: { error: string | null }) {
  return error ? <Alert tone="destructive">{error}</Alert> : null;
}

export interface EntryDialogProps {
  memberId: string;
  memberName: string;
  /** Replace this entry (R3-11) instead of recording a new one. */
  replacing?: AdminContributionEntryView | null;
  onClose: () => void;
  onDone: (result: AdminContributionOperationResultView) => void;
}

/** Record a contribution, add or deduct points, or replace an entry (design 4.7). */
export function EntryDialog({ memberId, memberName, replacing, onClose, onDone }: EntryDialogProps) {
  const write = useContributionWrite();
  const formId = "contribution-entry-form";
  const initialType: "award" | "adjustment" =
    replacing?.entry_type === "adjustment" ? "adjustment" : "award";
  const [entryType, setEntryType] = useState<"award" | "adjustment">(initialType);
  const [kind, setKind] = useState<string>(
    replacing && replacing.entry_type === "award" &&
      (MANUAL_KINDS as readonly string[]).includes(replacing.kind)
      ? replacing.kind
      : "special_contribution",
  );
  const [points, setPoints] = useState(replacing ? String(replacing.points) : "");
  const [contributedAt, setContributedAt] = useState(
    toDatetimeLocalValue(replacing?.contributed_at ?? new Date().toISOString()),
  );
  const [eventId, setEventId] = useState(replacing?.event_exists ? (replacing.event_id ?? "") : "");
  const [description, setDescription] = useState(replacing?.public_description ?? "");
  const [reason, setReason] = useState("");
  const [evidence, setEvidence] = useState<EvidenceItem[]>([]);
  const [local, setLocal] = useState<Record<string, string>>({});

  const pointsRequired = entryType === "adjustment" || kind === "special_contribution";

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const problems: Record<string, string> = {};
    const iso = toIsoUtcOrNull(contributedAt);
    if (!iso) problems.contributed_at = "Enter the date and time of the contribution.";
    const parsedPoints = Number(points);
    if (pointsRequired) {
      if (!Number.isInteger(parsedPoints)) problems.points = "Enter whole points.";
      else if (entryType === "adjustment" && (parsedPoints === 0 || Math.abs(parsedPoints) > 1000))
        problems.points = "Enter -1000 to 1000 points, not 0.";
      else if (entryType === "award" && (parsedPoints < 1 || parsedPoints > 1000))
        problems.points = "Enter 1 to 1000 points.";
    }
    if (eventId.trim() && !UUID_RE.test(eventId.trim())) problems.event_id = "Enter an event ID (UUID).";
    if (entryType === "adjustment" && !description.trim())
      problems.public_description = "An adjustment needs a public description.";
    if (description.trim().length > 280) problems.public_description = "Use at most 280 characters.";
    const reasonError = reasonProblem(reason);
    if (reasonError) problems.internal_reason = reasonError;
    setLocal(problems);
    if (Object.keys(problems).length > 0 || !iso) return;

    const body = (key: string): ContributionEntryBody => ({
      entry_type: entryType,
      kind: entryType === "adjustment" ? "adjustment" : kind,
      points: pointsRequired ? parsedPoints : null,
      contributed_at: iso,
      event_id: eventId.trim() || null,
      public_description: description.trim() || null,
      internal_reason: reason.trim(),
      idempotency_key: key,
      evidence: evidence.map((item) => item.input),
    });
    const { value: result } = await write.run((key) =>
      replacing
        ? replaceContributionEntry(replacing.id, body(key))
        : recordContributionEntry(memberId, body(key)),
    );
    if (result) onDone(result);
  };

  const errorFor = (field: string) => local[field] ?? write.fieldErrors[field];

  return (
    <Modal
      open
      size="lg"
      title={replacing ? `Replace entry for ${memberName}` : `Record contribution for ${memberName}`}
      onClose={() => {
        if (!write.submitting) onClose();
      }}
      footer={
        <DialogFooter
          formId={formId}
          onCancel={onClose}
          submitting={write.submitting}
          submitLabel={replacing ? "Replace entry" : "Save entry"}
        />
      }
    >
      <form id={formId} className="ui-flex-col gap-4" onSubmit={handleSubmit} noValidate>
        {replacing ? (
          <p className="ui-m-0 text-sm text-text-muted">
            The current entry ({labelOf(KIND_LABELS, replacing.kind)}, {replacing.points} points) is
            reversed and the new entry is recorded in the same step.
          </p>
        ) : null}
        <SelectField
          id="contribution-entry-type"
          label="Entry type"
          value={entryType}
          disabled={write.submitting}
          onChange={(e) => setEntryType(e.target.value as "award" | "adjustment")}
        >
          <option value="award">Award</option>
          <option value="adjustment">Add or deduct points</option>
        </SelectField>
        {entryType === "award" ? (
          <SelectField
            id="contribution-entry-kind"
            label="Activity"
            value={kind}
            disabled={write.submitting}
            onChange={(e) => setKind(e.target.value)}
          >
            {MANUAL_KINDS.map((k) => (
              <option key={k} value={k}>
                {labelOf(KIND_LABELS, k)}
              </option>
            ))}
          </SelectField>
        ) : null}
        {pointsRequired ? (
          <TextInput
            id="contribution-entry-points"
            label="Points"
            type="number"
            inputMode="numeric"
            required
            value={points}
            disabled={write.submitting}
            error={errorFor("points")}
            hint={entryType === "adjustment" ? "Negative to deduct. -1000 to 1000." : "1 to 1000."}
            onChange={(e) => setPoints(e.target.value)}
          />
        ) : (
          <p className="ui-m-0 text-sm text-text-muted">Organizer duty uses the points of its rule.</p>
        )}
        <TextInput
          id="contribution-entry-date"
          label="Contributed at"
          type="datetime-local"
          required
          value={contributedAt}
          disabled={write.submitting}
          error={errorFor("contributed_at")}
          hint="Asia/Ho_Chi_Minh time."
          onChange={(e) => setContributedAt(e.target.value)}
        />
        <TextInput
          id="contribution-entry-event"
          label="Event ID (optional)"
          autoCapitalize="none"
          spellCheck={false}
          className="font-mono"
          value={eventId}
          disabled={write.submitting}
          error={errorFor("event_id")}
          hint="A completed event."
          onChange={(e) => setEventId(e.target.value)}
        />
        <TextareaField
          id="contribution-entry-description"
          label={entryType === "adjustment" ? "Public description" : "Public description (optional)"}
          rows={2}
          maxLength={280}
          value={description}
          disabled={write.submitting}
          error={errorFor("public_description")}
          hint="Shown on the member's public contribution history."
          onChange={(e) => setDescription(e.target.value)}
        />
        <TextareaField
          id="contribution-entry-reason"
          label="Internal reason"
          rows={3}
          maxLength={1000}
          required
          value={reason}
          disabled={write.submitting}
          error={errorFor("internal_reason")}
          hint="Visible only to admins with a contribution role."
          onChange={(e) => setReason(e.target.value)}
        />
        <ContributionEvidenceField value={evidence} onChange={setEvidence} disabled={write.submitting} />
        <WriteError error={write.error} />
        <p className="ui-m-0 text-xs text-text-subtle">{STEP_UP_HELP}</p>
      </form>
      {write.stepUpElement}
    </Modal>
  );
}

/** A form with only the internal reason and evidence (reverse, credit source). */
function ReasonDialog({
  title,
  intro,
  submitLabel,
  onClose,
  send,
  onDone,
}: {
  title: string;
  intro: string;
  submitLabel: string;
  onClose: () => void;
  send: (body: {
    internal_reason: string;
    idempotency_key: string;
    evidence: EvidenceItem["input"][];
  }) => Promise<AdminContributionOperationResultView>;
  onDone: (result: AdminContributionOperationResultView) => void;
}) {
  const write = useContributionWrite();
  const formId = "contribution-reason-form";
  const [reason, setReason] = useState("");
  const [evidence, setEvidence] = useState<EvidenceItem[]>([]);
  const [problem, setProblem] = useState<string | null>(null);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const reasonError = reasonProblem(reason);
    setProblem(reasonError);
    if (reasonError) return;
    const { value: result } = await write.run((key) =>
      send({
        internal_reason: reason.trim(),
        idempotency_key: key,
        evidence: evidence.map((item) => item.input),
      }),
    );
    if (result) onDone(result);
  };

  return (
    <Modal
      open
      title={title}
      onClose={() => {
        if (!write.submitting) onClose();
      }}
      footer={
        <DialogFooter formId={formId} onCancel={onClose} submitting={write.submitting} submitLabel={submitLabel} />
      }
    >
      <form id={formId} className="ui-flex-col gap-4" onSubmit={handleSubmit} noValidate>
        <p className="ui-m-0 text-sm text-text-muted">{intro}</p>
        <TextareaField
          id="contribution-reason"
          label="Internal reason"
          rows={3}
          maxLength={1000}
          required
          value={reason}
          disabled={write.submitting}
          error={problem ?? write.fieldErrors.internal_reason}
          hint="Visible only to admins with a contribution role."
          onChange={(e) => setReason(e.target.value)}
        />
        <ContributionEvidenceField value={evidence} onChange={setEvidence} disabled={write.submitting} />
        <WriteError error={write.error} />
        <p className="ui-m-0 text-xs text-text-subtle">{STEP_UP_HELP}</p>
      </form>
      {write.stepUpElement}
    </Modal>
  );
}

export function ReverseDialog({
  entry,
  onClose,
  onDone,
}: {
  entry: AdminContributionEntryView;
  onClose: () => void;
  onDone: (result: AdminContributionOperationResultView) => void;
}) {
  return (
    <ReasonDialog
      title="Reverse entry"
      intro={`This records a reversal of ${entry.points} points (${labelOf(KIND_LABELS, entry.kind)}). The original entry stays in the ledger.`}
      submitLabel="Reverse entry"
      onClose={onClose}
      onDone={onDone}
      send={(body) => reverseContributionEntry(entry.id, body)}
    />
  );
}

export function CreditSourceDialog({
  memberId,
  source,
  onClose,
  onDone,
}: {
  memberId: string;
  source: AdminContributionSourceView;
  onClose: () => void;
  onDone: (result: AdminContributionOperationResultView) => void;
}) {
  return (
    <ReasonDialog
      title="Credit source"
      intro={`Award ${labelOf(KIND_LABELS, source.kind)} for this ${labelOf(SOURCE_TYPE_LABELS, source.source_type).toLowerCase()}${source.event_title ? ` (${source.event_title})` : ""}.`}
      submitLabel="Credit source"
      onClose={onClose}
      onDone={onDone}
      send={(body) =>
        creditContributionSource(memberId, {
          ...body,
          source_type: source.source_type,
          source_id: source.source_id,
        })
      }
    />
  );
}

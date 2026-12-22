import { useCallback, useEffect, useState, type FormEvent } from "react";
import { ApiError } from "../../../lib/api";
import {
  applyRescore,
  createContributionRuleVersion,
  getContributionRules,
  previewRescore,
  type ContributionRescoreBody,
} from "../../../lib/contributionsApi";
import { getFriendlyErrorMessage } from "../../../lib/errors";
import { formatEventDateTime, toIsoUtcOrNull } from "../../../lib/format";
import type {
  AdminContributionRescorePreviewView,
  AdminContributionRuleView,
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
import { AUTOMATIC_KINDS, KIND_LABELS, labelOf } from "./contributionLabels";
import { STEP_UP_HELP, useContributionWrite } from "./useContributionWrite";

const ALL_KINDS = Object.keys(KIND_LABELS).filter((k) => k !== "adjustment");

function reasonProblem(reason: string): string | null {
  const n = reason.trim().length;
  return n < 5 || n > 1000 ? "Enter an internal reason of 5 to 1000 characters." : null;
}

function RuleVersionDialog({ onClose, onDone }: { onClose: () => void; onDone: () => void }) {
  const write = useContributionWrite();
  const formId = "contribution-rule-form";
  const [kind, setKind] = useState(ALL_KINDS[0]);
  const [enabled, setEnabled] = useState(true);
  const [points, setPoints] = useState("");
  const [effectiveFrom, setEffectiveFrom] = useState("");
  const [reason, setReason] = useState("");
  const [problem, setProblem] = useState<string | null>(null);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const iso = toIsoUtcOrNull(effectiveFrom);
    const p = Number(points);
    const needsPoints = enabled && kind !== "special_contribution";
    const issue = !iso
      ? "Enter when the version starts."
      : needsPoints && !(Number.isInteger(p) && p >= 1 && p <= 1000)
        ? "Enter 1 to 1000 points."
        : reasonProblem(reason);
    setProblem(issue);
    if (issue || !iso) return;
    const { value } = await write.run((key) =>
      createContributionRuleVersion({
        kind,
        enabled,
        points: needsPoints ? p : null,
        effective_from: iso,
        internal_reason: reason.trim(),
        idempotency_key: key,
      }),
    );
    if (value) onDone();
  };

  return (
    <Modal
      open
      title="New rule version"
      onClose={() => {
        if (!write.submitting) onClose();
      }}
      footer={
        <div className="ui-flex ui-justify-end gap-2">
          <Button type="button" variant="secondary" disabled={write.submitting} onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" form={formId} loading={write.submitting}>
            Save version
          </Button>
        </div>
      }
    >
      <form id={formId} className="ui-flex-col gap-4" onSubmit={handleSubmit} noValidate>
        <p className="ui-m-0 text-sm text-text-muted">
          A new version applies to contributions from its start time. Existing awards keep their
          points unless you re-score them.
        </p>
        <SelectField id="rule-kind" label="Activity" value={kind} onChange={(e) => setKind(e.target.value)}>
          {ALL_KINDS.map((k) => (
            <option key={k} value={k}>
              {labelOf(KIND_LABELS, k)}
            </option>
          ))}
        </SelectField>
        <div className="ui-flex ui-items-center gap-2">
          <input
            id="rule-enabled"
            type="checkbox"
            checked={enabled}
            onChange={(e) => setEnabled(e.currentTarget.checked)}
          />
          <label htmlFor="rule-enabled" className="text-sm text-text-strong">
            Earns points
          </label>
        </div>
        {enabled && kind !== "special_contribution" ? (
          <TextInput
            id="rule-points"
            label="Points"
            type="number"
            inputMode="numeric"
            value={points}
            onChange={(e) => setPoints(e.target.value)}
          />
        ) : null}
        <TextInput
          id="rule-effective-from"
          label="Starts at"
          type="datetime-local"
          value={effectiveFrom}
          hint="Asia/Ho_Chi_Minh time. Now or up to 366 days ahead."
          onChange={(e) => setEffectiveFrom(e.target.value)}
        />
        <TextareaField
          id="rule-reason"
          label="Internal reason"
          rows={3}
          maxLength={1000}
          value={reason}
          onChange={(e) => setReason(e.target.value)}
        />
        {problem ? <Alert tone="destructive">{problem}</Alert> : null}
        {write.error ? <Alert tone="destructive">{write.error}</Alert> : null}
        <p className="ui-m-0 text-xs text-text-subtle">{STEP_UP_HELP}</p>
      </form>
      {write.stepUpElement}
    </Modal>
  );
}

function RescoreDialog({ onClose, onDone }: { onClose: () => void; onDone: () => void }) {
  const write = useContributionWrite();
  const formId = "contribution-rescore-form";
  const [kind, setKind] = useState<string>(AUTOMATIC_KINDS[0]);
  const [mode, setMode] = useState<"points" | "disable">("points");
  const [points, setPoints] = useState("");
  const [effectiveFrom, setEffectiveFrom] = useState("");
  const [reason, setReason] = useState("");
  const [preview, setPreview] = useState<AdminContributionRescorePreviewView | null>(null);
  const [previewing, setPreviewing] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const body = (): ContributionRescoreBody | null => {
    const iso = toIsoUtcOrNull(effectiveFrom);
    if (!iso) return null;
    return mode === "points"
      ? { kind, effective_from: iso, points: Number(points) }
      : { kind, effective_from: iso, enabled: false };
  };

  const runPreview = async () => {
    const b = body();
    if (!b) {
      setProblem("Enter when the re-score starts.");
      return;
    }
    if (mode === "points" && !(Number(points) >= 1 && Number(points) <= 1000)) {
      setProblem("Enter 1 to 1000 points.");
      return;
    }
    setProblem(null);
    setPreviewing(true);
    try {
      setPreview(await previewRescore(b));
    } catch (err) {
      setProblem(getFriendlyErrorMessage(err));
    } finally {
      setPreviewing(false);
    }
  };

  const handleApply = async (e: FormEvent) => {
    e.preventDefault();
    const b = body();
    if (!b || !preview) return;
    const issue = reasonProblem(reason);
    setProblem(issue);
    if (issue) return;
    const { value, error } = await write.run((key) =>
      applyRescore({
        ...b,
        preview_hash: preview.preview_hash,
        internal_reason: reason.trim(),
        idempotency_key: key,
      }),
    );
    if (value) {
      onDone();
      return;
    }
    if (error instanceof ApiError && error.code === "rescore_preview_stale" && error.errors?.preview) {
      setPreview(error.errors.preview as AdminContributionRescorePreviewView);
    }
  };

  return (
    <Modal
      open
      size="xl"
      title="Re-score past awards"
      onClose={() => {
        if (!write.submitting) onClose();
      }}
      footer={
        <div className="ui-flex ui-flex-wrap ui-justify-end gap-2">
          <Button type="button" variant="secondary" disabled={write.submitting} onClick={onClose}>
            Cancel
          </Button>
          <Button type="button" variant="outline" loading={previewing} onClick={() => void runPreview()}>
            {preview ? "Preview again" : "Preview"}
          </Button>
          <Button type="submit" form={formId} loading={write.submitting} disabled={!preview}>
            Apply re-score
          </Button>
        </div>
      }
    >
      <form id={formId} className="ui-flex-col gap-4" onSubmit={handleApply} noValidate>
        <div className="grid gap-3 sm:grid-cols-2">
          <SelectField
            id="rescore-kind"
            label="Activity"
            value={kind}
            onChange={(e) => {
              setKind(e.target.value);
              setPreview(null);
            }}
          >
            {AUTOMATIC_KINDS.map((k) => (
              <option key={k} value={k}>
                {labelOf(KIND_LABELS, k)}
              </option>
            ))}
          </SelectField>
          <SelectField
            id="rescore-mode"
            label="Change"
            value={mode}
            onChange={(e) => {
              setMode(e.target.value as "points" | "disable");
              setPreview(null);
            }}
          >
            <option value="points">Set new points</option>
            <option value="disable">Stop awarding</option>
          </SelectField>
          {mode === "points" ? (
            <TextInput
              id="rescore-points"
              label="New points"
              type="number"
              inputMode="numeric"
              value={points}
              onChange={(e) => {
                setPoints(e.target.value);
                setPreview(null);
              }}
            />
          ) : null}
          <TextInput
            id="rescore-effective-from"
            label="From"
            type="datetime-local"
            value={effectiveFrom}
            hint="Asia/Ho_Chi_Minh time, in the past."
            onChange={(e) => {
              setEffectiveFrom(e.target.value);
              setPreview(null);
            }}
          />
        </div>
        {preview ? (
          <section aria-labelledby="rescore-preview-heading" className="ui-flex-col gap-2">
            <h3 id="rescore-preview-heading" className="ui-m-0 text-base font-semibold text-text-strong">
              Preview: {preview.row_count} rows, {preview.points_delta >= 0 ? "+" : ""}
              {preview.points_delta} points
            </h3>
            {preview.actor_affected ? (
              <Alert tone="warning">Your own record is affected. Another admin must apply this re-score.</Alert>
            ) : null}
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>Member</TableHead>
                  <TableHead>Contributed</TableHead>
                  <TableHead>Points</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {preview.affected.slice(0, 50).map((row) => (
                  <TableRow key={row.entry_id}>
                    <TableCell>{row.member.name}</TableCell>
                    <TableCell className="font-mono text-xs">{formatEventDateTime(row.contributed_at)}</TableCell>
                    <TableCell className="tabular-nums">
                      {row.old_points} to {row.new_points ?? "removed"}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
            {preview.affected.length > 50 ? (
              <p className="ui-m-0 text-xs text-text-muted">
                Showing 50 of {preview.affected.length} affected awards.
              </p>
            ) : null}
            <TextareaField
              id="rescore-reason"
              label="Internal reason"
              rows={3}
              maxLength={1000}
              value={reason}
              onChange={(e) => setReason(e.target.value)}
            />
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

export function RulesTab({ canConfigure }: { canConfigure: boolean }) {
  const [rules, setRules] = useState<AdminContributionRuleView[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [dialog, setDialog] = useState<"rule" | "rescore" | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const load = useCallback(async (signal?: AbortSignal) => {
    try {
      const res = await getContributionRules(signal);
      setRules(res.data);
      setError(null);
    } catch (err) {
      if (!signal?.aborted) setError(getFriendlyErrorMessage(err));
    }
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) void load(controller.signal);
    });
    return () => controller.abort();
  }, [load]);

  return (
    <div className="ui-flex-col gap-4">
      {canConfigure ? (
        <div className="ui-flex ui-flex-wrap gap-2">
          <Button type="button" size="sm" onClick={() => setDialog("rule")}>
            New rule version
          </Button>
          <Button type="button" size="sm" variant="outline" onClick={() => setDialog("rescore")}>
            Re-score past awards
          </Button>
        </div>
      ) : (
        <p className="ui-m-0 text-sm text-text-muted">
          Changing rules requires the contributions configure capability.
        </p>
      )}
      {notice ? <Alert tone="success">{notice}</Alert> : null}
      {error ? <Alert tone="destructive">{error}</Alert> : null}
      {rules === null && !error ? (
        <p className="ui-m-0 text-sm text-text-muted" role="status">
          Loading rules...
        </p>
      ) : null}
      {rules ? (
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>Activity</TableHead>
              <TableHead>Points</TableHead>
              <TableHead>Starts</TableHead>
              <TableHead>Changed by</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {rules.map((rule) => (
              <TableRow key={rule.id}>
                <TableCell>
                  <span className="ui-flex ui-flex-wrap ui-items-center gap-2">
                    {labelOf(KIND_LABELS, rule.kind)}
                    {rule.in_force ? <Badge tone="ink">In force</Badge> : null}
                    {!rule.enabled ? <Badge tone="outline">No points</Badge> : null}
                  </span>
                </TableCell>
                <TableCell className="tabular-nums">{rule.points ?? "Set per award"}</TableCell>
                <TableCell className="font-mono text-xs">{formatEventDateTime(rule.effective_from)}</TableCell>
                <TableCell>{rule.created_by?.name ?? "System"}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      ) : null}
      {dialog === "rule" ? (
        <RuleVersionDialog
          onClose={() => setDialog(null)}
          onDone={() => {
            setDialog(null);
            setNotice("Rule version saved.");
            void load();
          }}
        />
      ) : null}
      {dialog === "rescore" ? (
        <RescoreDialog
          onClose={() => setDialog(null)}
          onDone={() => {
            setDialog(null);
            setNotice("Re-score applied.");
            void load();
          }}
        />
      ) : null}
    </div>
  );
}

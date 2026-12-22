import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError } from "../../lib/api";
import {
  getAdminFeatureSwitches,
  patchAdminFeatureSwitch,
} from "../../lib/contributionsApi";
import {
  getFriendlyErrorMessage,
  parseStepUpRequiredError,
  type StepUpRequiredDetails,
} from "../../lib/errors";
import { formatEventDateTime } from "../../lib/format";
import { useRealtimeDirtyNotice } from "../../hooks/useRealtimeDirtyNotice";
import type {
  AdminFeatureSwitchesView,
  AdminFeatureSwitchView,
} from "../../types/api";
import { StepUpModal } from "../account/StepUpModal";
import { Alert } from "../ui/Alert";
import { Button } from "../ui/Button";
import { Badge, Card } from "../ui/Card";
import { RemoteUpdateNotice } from "../ui/RemoteUpdateNotice";

/** Where a Google step-up returns to (design 4.15). */
export const FEATURE_SWITCHES_STEP_UP_RETURN = "/admin/settings";
export const LEADERBOARD_ROLLOUT_RUNBOOK =
  "docs/runbooks/community-leaderboard-rollout.md";
const READ_ONLY_HINT = "Requires the contributions configure capability";

/** Rollout guard steps (`409 leaderboard_rollout_incomplete`, `errors.missing`). */
const ROLLOUT_STEP_TEXT: Record<string, string> = {
  backfill_apply:
    "Run the contribution backfill in apply mode (contributions_backfill mode:apply).",
  consistency_report:
    "After the backfill, run a full consistency report (contributions_reconcile mode:report scope:all).",
  clean_consistency_report:
    "The latest consistency report found drift. Run contributions_reconcile mode:repair, then another full report.",
};

function rolloutSteps(missing: unknown): string[] {
  if (!Array.isArray(missing)) return [];
  return missing
    .filter((m): m is string => typeof m === "string")
    .map((m) => ROLLOUT_STEP_TEXT[m] ?? m);
}

interface RowFeedback {
  key: string;
  tone: "success" | "destructive";
  message: string;
}

function rowIds(key: string) {
  const base = `feature-switch-${key.replace(/[^a-z0-9]+/gi, "-")}`;
  return {
    input: base,
    desc: `${base}-desc`,
    meta: `${base}-meta`,
    hint: `${base}-hint`,
    feedback: `${base}-feedback`,
  };
}

export function AdminFeatureSwitchesSection() {
  const [view, setView] = useState<AdminFeatureSwitchesView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [pendingKey, setPendingKey] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<RowFeedback | null>(null);
  const [rollout, setRollout] = useState<{ key: string; steps: string[] } | null>(
    null,
  );
  const [stepUp, setStepUp] = useState<{
    details: StepUpRequiredDetails;
    key: string;
    enabled: boolean;
  } | null>(null);
  const reqSeqRef = useRef(0);
  const inFlightRef = useRef(false);

  const load = useCallback(async (signal?: AbortSignal) => {
    const reqId = ++reqSeqRef.current;
    try {
      const res = await getAdminFeatureSwitches({ signal });
      if (signal?.aborted || reqId !== reqSeqRef.current) return;
      setView(res);
      setLoadError(null);
    } catch (err) {
      if (err instanceof DOMException && err.name === "AbortError") return;
      if (reqId === reqSeqRef.current) setLoadError(getFriendlyErrorMessage(err));
    } finally {
      if (!signal?.aborted && reqId === reqSeqRef.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) void load(controller.signal);
    });
    return () => controller.abort();
  }, [load]);

  const remote = useRealtimeDirtyNotice({
    module: "realtime.admin_dashboard",
    topics: ["admin:settings"],
    isDirty: pendingKey !== null || stepUp !== null,
    onCleanUpdate: () => load(),
  });

  const submit = async (key: string, enabled: boolean) => {
    if (inFlightRef.current) return;
    inFlightRef.current = true;
    setPendingKey(key);
    setFeedback(null);
    setRollout(null);
    try {
      const updated = await patchAdminFeatureSwitch(key, enabled);
      reqSeqRef.current += 1;
      setView(updated);
      const label = updated.switches.find((s) => s.key === key)?.label ?? key;
      setFeedback({
        key,
        tone: "success",
        message: `${label} is now ${enabled ? "on" : "off"}.`,
      });
    } catch (err) {
      const details = parseStepUpRequiredError(err);
      if (details) {
        setStepUp({ details, key, enabled });
        return;
      }
      if (err instanceof ApiError && err.code === "leaderboard_rollout_incomplete") {
        setRollout({ key, steps: rolloutSteps(err.errors?.missing) });
        return;
      }
      setFeedback({ key, tone: "destructive", message: getFriendlyErrorMessage(err) });
    } finally {
      inFlightRef.current = false;
      setPendingKey(null);
    }
  };

  const renderRow = (item: AdminFeatureSwitchView) => {
    const ids = rowIds(item.key);
    const pending = pendingKey === item.key;
    const readOnly = !item.can_edit;
    const describedBy = [
      ids.desc,
      ids.meta,
      readOnly ? ids.hint : null,
      feedback?.key === item.key || rollout?.key === item.key ? ids.feedback : null,
    ]
      .filter(Boolean)
      .join(" ");
    return (
      <div
        key={item.key}
        className="grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-start gap-4 py-3 first:pt-1 last:pb-1"
      >
        <div className="min-w-0">
          <div className="ui-flex ui-flex-wrap ui-items-center gap-2">
            <label
              htmlFor={ids.input}
              className="cursor-pointer font-medium text-text-strong"
            >
              {item.label}
            </label>
            <code className="rounded-sm bg-surface-muted px-1.5 py-0.5 font-mono text-2xs text-text-muted">
              {item.key}
            </code>
            <Badge tone={item.enabled ? "ink" : "outline"}>
              {item.enabled ? "On" : "Off"}
            </Badge>
            {item.requires_step_up ? (
              <Badge tone="neutral">Needs identity check</Badge>
            ) : null}
            {pending ? (
              <span className="text-xs text-text-muted" role="status">
                Saving...
              </span>
            ) : null}
          </div>
          <p id={ids.desc} className="ui-m-0 mt-1 text-xs text-text-muted">
            {item.description}
          </p>
          <p id={ids.meta} className="ui-m-0 mt-1 text-2xs text-text-subtle">
            {item.updated_at ? (
              <>
                Last changed{" "}
                <time dateTime={item.updated_at}>
                  {formatEventDateTime(item.updated_at)}
                </time>
                {item.updated_by ? ` by ${item.updated_by.name}` : null}
              </>
            ) : (
              "Initial value from the server configuration"
            )}
          </p>
          {readOnly ? (
            <p id={ids.hint} className="ui-m-0 mt-1 text-xs text-text-muted">
              {READ_ONLY_HINT}
            </p>
          ) : null}
          {item.rollout && !item.rollout.ready && !item.enabled ? (
            <p className="ui-m-0 mt-1 text-xs text-text-muted">
              Rollout steps left: {rolloutSteps(item.rollout.missing).length}
            </p>
          ) : null}
          {feedback?.key === item.key || rollout?.key === item.key ? (
            <div id={ids.feedback} className="mt-2">
              {rollout?.key === item.key ? (
                <Alert tone="warning" title="Finish the rollout steps first">
                  <p className="ui-m-0">
                    The community leaderboard stays off until these steps are done:
                  </p>
                  <ul className="ui-m-0 mt-1 list-disc pl-5">
                    {rollout.steps.map((step) => (
                      <li key={step}>{step}</li>
                    ))}
                  </ul>
                  <p className="ui-m-0 mt-1">
                    See the runbook <code className="font-mono">{LEADERBOARD_ROLLOUT_RUNBOOK}</code>.
                  </p>
                </Alert>
              ) : null}
              {feedback?.key === item.key ? (
                <Alert tone={feedback.tone}>{feedback.message}</Alert>
              ) : null}
            </div>
          ) : null}
        </div>
        <input
          id={ids.input}
          type="checkbox"
          switch=""
          role="switch"
          aria-checked={item.enabled}
          aria-describedby={describedBy}
          aria-busy={pending || undefined}
          checked={item.enabled}
          disabled={readOnly || pendingKey !== null || stepUp !== null}
          onChange={(e) => void submit(item.key, e.currentTarget.checked)}
        />
      </div>
    );
  };

  return (
    <section
      aria-labelledby="feature-switches-heading"
      className="ui-flex-col ui-gap-4"
    >
      <div className="min-w-0">
        <h2
          id="feature-switches-heading"
          className="ui-m-0 text-lg font-semibold leading-heading text-text-strong"
        >
          Feature switches
        </h2>
        <p className="ui-m-0 mt-1 text-sm text-text-muted">
          Turn platform features on or off without a restart. Visitors see the change on their next
          page load.
        </p>
      </div>

      <RemoteUpdateNotice
        visible={remote.hasRemoteUpdate}
        message="Another admin changed these switches. Refresh to see the latest values."
        actionLabel="Refresh"
        onSyncLatest={() => remote.syncNow(() => load())}
        onDismiss={remote.dismiss}
      />

      {loading && !view ? (
        <Card className="text-sm text-text-muted" role="status">
          Loading feature switches...
        </Card>
      ) : !view ? (
        <Card
          className="ui-flex ui-flex-wrap ui-items-center ui-justify-between gap-3 border-border-default bg-surface-muted"
          role="status"
        >
          <div className="min-w-0 text-sm text-text-muted">
            <strong className="font-semibold text-text-strong">
              Could not load feature switches.
            </strong>{" "}
            {loadError}
          </div>
          <Button
            type="button"
            size="sm"
            variant="secondary"
            onClick={() => {
              setLoading(true);
              void load();
            }}
          >
            Try again
          </Button>
        </Card>
      ) : (
        <Card className="ui-flex-col ui-gap-3">
          <div className="divide-y divide-border-hairline">
            {view.switches.map(renderRow)}
          </div>
          {view.recent_audits.length > 0 ? (
            <div className="border-0 border-t border-solid border-border-hairline pt-3">
              <h3 className="ui-m-0 text-sm font-semibold text-text-strong">
                Recent switch changes
              </h3>
              <ul className="ui-m-0 mt-2 list-none space-y-1 p-0 text-xs text-text-muted">
                {view.recent_audits.map((audit) => {
                  const label =
                    view.switches.find((s) => s.key === audit.switch)?.label ?? audit.switch;
                  return (
                    <li key={`${audit.switch}-${audit.at}`}>
                      <span className="font-medium text-text-strong">{label}</span>{" "}
                      {audit.old_value ? "On" : "Off"} to {audit.new_value ? "On" : "Off"}
                      {audit.actor ? ` by ${audit.actor.name}` : null},{" "}
                      <time dateTime={audit.at} className="font-mono">
                        {formatEventDateTime(audit.at)}
                      </time>
                    </li>
                  );
                })}
              </ul>
            </div>
          ) : null}
        </Card>
      )}

      {stepUp ? (
        <StepUpModal
          open
          action={stepUp.details.action}
          allowedMethods={stepUp.details.allowedMethods}
          googleRedirectAfter={FEATURE_SWITCHES_STEP_UP_RETURN}
          onClose={() => setStepUp(null)}
          onVerified={async () => {
            const retry = stepUp;
            setStepUp(null);
            // The proof is in the step-up cookie; the PATCH consumes it.
            await submit(retry.key, retry.enabled);
          }}
        />
      ) : null}
    </section>
  );
}

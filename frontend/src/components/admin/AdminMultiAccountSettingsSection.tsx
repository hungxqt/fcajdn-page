import { useCallback, useEffect, useRef, useState } from "react";
import { RefreshCw } from "lucide-react";
import { Alert } from "../ui/Alert";
import { Button } from "../ui/Button";
import { Badge, Card } from "../ui/Card";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { useEventStream } from "../../hooks/useEventStream";
import {
  getAdminMultiAccountSettings,
  updateAdminMultiAccountSettings,
} from "../../lib/accountsApi";
import { getFriendlyErrorMessage } from "../../lib/errors";
import { formatEventDateTime } from "../../lib/format";
import type { AdminMultiAccountSettingsView } from "../../types/api";

const SWITCH_ID = "multi-account-switch";
const DESCRIPTION_ID = "multi-account-desc";

const CONFIRM_COPY = {
  on: {
    title: "Turn on multiple accounts per browser?",
    description:
      "People can add up to 5 accounts on one browser and switch between them from the account menu. Switching into an admin or event staff account always asks for a full sign-in.",
    confirmLabel: "Turn on",
  },
  off: {
    title: "Turn off multiple accounts per browser?",
    description:
      "Adding and switching accounts stops at once. Nobody is signed out now; the extra accounts of each browser are signed out at that browser's next sign-in or sign-out.",
    confirmLabel: "Turn off",
  },
} as const;

/**
 * Admin toggle of the `multi_account_enabled` flag (ADR-multi-account 4.1), next to the realtime
 * section of the Settings page. The switch flips only after the confirmed PATCH succeeds.
 */
export function AdminMultiAccountSettingsSection() {
  const [settings, setSettings] = useState<AdminMultiAccountSettingsView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [confirmValue, setConfirmValue] = useState<boolean | null>(null);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [saveSuccess, setSaveSuccess] = useState<string | null>(null);

  const reqSeqRef = useRef(0);
  const mutationSeqRef = useRef(0);
  const inFlightRef = useRef(false);
  const activeControllerRef = useRef<AbortController | null>(null);
  const loadedRef = useRef(false);

  const loadSettings = useCallback(
    async (externalSignal?: AbortSignal, options?: { silent?: boolean }) => {
      activeControllerRef.current?.abort();
      const controller = new AbortController();
      activeControllerRef.current = controller;
      const onExternalAbort = () => controller.abort();
      externalSignal?.addEventListener("abort", onExternalAbort, { once: true });
      const reqId = ++reqSeqRef.current;
      const mutationAtStart = mutationSeqRef.current;
      const silent = Boolean(options?.silent && loadedRef.current);
      try {
        await Promise.resolve();
        if (controller.signal.aborted || reqId !== reqSeqRef.current) return;
        if (!silent) {
          setLoading(true);
          setLoadError(null);
        }
        const res = await getAdminMultiAccountSettings(controller.signal);
        if (
          controller.signal.aborted ||
          reqId !== reqSeqRef.current ||
          mutationAtStart !== mutationSeqRef.current
        ) {
          return;
        }
        loadedRef.current = true;
        setSettings(res);
        setLoadError(null);
      } catch (err) {
        if (err instanceof DOMException && err.name === "AbortError") return;
        if (
          !controller.signal.aborted &&
          reqId === reqSeqRef.current &&
          mutationAtStart === mutationSeqRef.current &&
          !silent
        ) {
          setLoadError(getFriendlyErrorMessage(err));
        }
      } finally {
        externalSignal?.removeEventListener("abort", onExternalAbort);
        if (!controller.signal.aborted && reqId === reqSeqRef.current && !silent) {
          setLoading(false);
        }
        if (activeControllerRef.current === controller) {
          activeControllerRef.current = null;
        }
      }
    },
    [],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) void loadSettings(controller.signal);
    });
    return () => controller.abort();
  }, [loadSettings]);

  // Another admin's change shows up here without a reload.
  useEventStream({
    module: "realtime.admin_dashboard",
    topics: ["admin:settings"],
    onEvent: () => void loadSettings(undefined, { silent: true }),
    onResync: () => void loadSettings(undefined, { silent: true }),
  });

  const saveConfirmed = async () => {
    const nextEnabled = confirmValue;
    if (nextEnabled === null || inFlightRef.current) return;
    inFlightRef.current = true;
    setSaving(true);
    setSaveError(null);
    setSaveSuccess(null);
    try {
      const updated = await updateAdminMultiAccountSettings(nextEnabled);
      mutationSeqRef.current += 1;
      setSettings(updated);
      setSaveSuccess(
        updated.enabled
          ? "Multiple accounts per browser is now on."
          : "Multiple accounts per browser is now off.",
      );
    } catch (err) {
      setSaveError(getFriendlyErrorMessage(err));
    } finally {
      inFlightRef.current = false;
      setSaving(false);
      setConfirmValue(null);
    }
  };

  const confirmCopy = confirmValue === null ? null : CONFIRM_COPY[confirmValue ? "on" : "off"];

  return (
    <section aria-labelledby="multi-account-settings-heading" className="ui-flex-col ui-gap-4">
      <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between gap-3">
        <div className="min-w-0">
          <h2
            id="multi-account-settings-heading"
            className="ui-m-0 text-lg font-semibold leading-heading text-text-strong"
          >
            Multiple accounts per browser
          </h2>
          <p className="ui-m-0 mt-1 text-sm text-text-muted">
            Let people stay signed in to several accounts on one browser and switch between them.
          </p>
        </div>
        <div className="ui-flex ui-flex-wrap ui-items-center gap-3 text-xs text-text-muted">
          {settings?.updated_at ? (
            <span>
              Changed <strong>{formatEventDateTime(settings.updated_at)}</strong>
            </span>
          ) : null}
          <Button
            type="button"
            size="sm"
            variant="outline"
            loading={loading}
            disabled={saving}
            onClick={() => void loadSettings()}
          >
            <RefreshCw className="size-ext-14" aria-hidden="true" />
            Refresh
          </Button>
        </div>
      </div>

      {saveError ? (
        <Alert tone="destructive" title="Could not save the multi-account setting">
          {saveError}
        </Alert>
      ) : null}
      {saveSuccess ? <Alert tone="success">{saveSuccess}</Alert> : null}

      {loading && !settings ? (
        <Card className="text-sm text-text-muted" role="status">
          Loading the multi-account setting...
        </Card>
      ) : !settings ? (
        <Card
          className="ui-flex ui-flex-wrap ui-items-center ui-justify-between gap-3 border-border-default bg-surface-muted"
          role="status"
        >
          <div className="min-w-0 text-sm text-text-muted">
            <strong className="font-semibold text-text-strong">
              Could not load the multi-account setting.
            </strong>{" "}
            {loadError ?? "The server did not return the setting."}
          </div>
          <Button type="button" size="sm" variant="secondary" onClick={() => void loadSettings()}>
            Try again
          </Button>
        </Card>
      ) : (
        <Card className="ui-flex-col ui-gap-4">
          <div className="grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-start gap-4">
            <div className="min-w-0">
              <div className="ui-flex ui-flex-wrap ui-items-center gap-2">
                <label
                  htmlFor={SWITCH_ID}
                  className="cursor-pointer text-base font-semibold leading-heading text-text-strong"
                >
                  Allow multiple accounts per browser
                </label>
                <Badge tone={settings.enabled ? "ink" : "neutral"}>
                  {settings.enabled ? "On" : "Off"}
                </Badge>
                {saving ? (
                  <span className="text-xs text-text-muted" role="status">
                    Saving...
                  </span>
                ) : null}
              </div>
              <p id={DESCRIPTION_ID} className="ui-m-0 mt-1 text-sm text-text-muted">
                Up to 5 accounts per browser, one active at a time across its tabs. Switching
                into an admin or event staff account always asks for a full sign-in. Turning
                this off stops adding and switching at once and signs nobody out.
              </p>
            </div>
            <input
              id={SWITCH_ID}
              type="checkbox"
              switch=""
              role="switch"
              aria-checked={settings.enabled}
              aria-describedby={DESCRIPTION_ID}
              aria-busy={saving || undefined}
              checked={settings.enabled}
              disabled={saving || confirmValue !== null}
              onChange={(e) => {
                setSaveError(null);
                setSaveSuccess(null);
                setConfirmValue(e.currentTarget.checked);
              }}
            />
          </div>
        </Card>
      )}

      <ConfirmDialog
        open={confirmCopy !== null}
        destructive={confirmValue === false}
        busy={saving}
        title={confirmCopy?.title ?? ""}
        description={confirmCopy?.description ?? ""}
        confirmLabel={confirmCopy?.confirmLabel ?? "Confirm"}
        cancelLabel="Cancel"
        onConfirm={() => void saveConfirmed()}
        onCancel={() => {
          if (!saving) setConfirmValue(null);
        }}
      />
    </section>
  );
}

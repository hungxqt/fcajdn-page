import { useCallback, useEffect, useRef, useState } from "react";
import { RefreshCw } from "lucide-react";
import { AdminMobileCard, AdminTableRegion } from "./AdminPage";
import { useAdminMobileLayout } from "./useAdminMobileLayout";
import { Alert } from "../ui/Alert";
import { Button } from "../ui/Button";
import { Badge, Card } from "../ui/Card";
import { LiveStatusBadge } from "../ui/LiveStatusBadge";
import { StatusPill } from "../ui/StatusPill";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../ui/shadcn/table";
import { useRealtime } from "../../context/RealtimeContext";
import { useEventStream } from "../../hooks/useEventStream";
import { getFriendlyErrorMessage } from "../../lib/errors";
import { formatEventDateTime } from "../../lib/format";
import {
  getAdminRealtimeSettings,
  patchAdminRealtimeSettings,
  type AdminRealtimeSettingsPatchPayload,
  type AdminRealtimeSettingsView,
  type PublicRealtimeConfigView,
} from "../../lib/realtimeApi";

function toPublicRealtimeConfig(
  settings: AdminRealtimeSettingsView,
): PublicRealtimeConfigView {
  return {
    enabled: settings.enabled,
    modules: Object.fromEntries(
      settings.modules.map((mod) => [mod.key, mod.enabled]),
    ),
    version: settings.version,
  };
}

function formatToggleTransition(oldValue: boolean, newValue: boolean): string {
  return `${oldValue ? "On" : "Off"} → ${newValue ? "On" : "Off"}`;
}

export function AdminRealtimeSettingsSection() {
  const { applyServerConfig } = useRealtime();
  const mobile = useAdminMobileLayout();

  const [settings, setSettings] = useState<AdminRealtimeSettingsView | null>(
    null,
  );
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [savingTarget, setSavingTarget] = useState<string | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [saveSuccess, setSaveSuccess] = useState<string | null>(null);

  const settingsRef = useRef<AdminRealtimeSettingsView | null>(null);
  const reqSeqRef = useRef(0);
  const mutationSeqRef = useRef(0);
  const inFlightRef = useRef(false);
  const activeControllerRef = useRef<AbortController | null>(null);

  useEffect(() => {
    settingsRef.current = settings;
  }, [settings]);

  const loadSettings = useCallback(
    async (
      externalSignal?: AbortSignal,
      options?: { silent?: boolean },
    ) => {
      activeControllerRef.current?.abort();
      const controller = new AbortController();
      activeControllerRef.current = controller;
      const onExternalAbort = () => controller.abort();
      externalSignal?.addEventListener("abort", onExternalAbort, { once: true });

      const reqId = ++reqSeqRef.current;
      const mutationAtStart = mutationSeqRef.current;
      const silent = Boolean(options?.silent && settingsRef.current !== null);

      try {
        await Promise.resolve();
        if (controller.signal.aborted || reqId !== reqSeqRef.current) return;
        if (!silent) {
          setLoading(true);
          setLoadError(null);
        }
        const res = await getAdminRealtimeSettings(controller.signal);
        if (
          controller.signal.aborted ||
          reqId !== reqSeqRef.current ||
          mutationAtStart !== mutationSeqRef.current
        ) {
          return;
        }
        setSettings(res);
        setLoadError(null);
        applyServerConfig(toPublicRealtimeConfig(res));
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
    [applyServerConfig],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadSettings(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadSettings]);

  useEventStream({
    module: "realtime.admin_dashboard",
    topics: ["admin:settings"],
    onEvent: () => {
      void loadSettings(undefined, { silent: true });
    },
    onResync: () => {
      void loadSettings(undefined, { silent: true });
    },
  });

  const applyMutation = async (
    targetKey: string,
    payload: AdminRealtimeSettingsPatchPayload,
    successMessage: (updated: AdminRealtimeSettingsView) => string,
  ) => {
    if (!settings || inFlightRef.current) return;
    inFlightRef.current = true;
    setSavingTarget(targetKey);
    setSaveError(null);
    setSaveSuccess(null);

    try {
      const updated = await patchAdminRealtimeSettings(payload);
      mutationSeqRef.current += 1;
      setSettings(updated);
      applyServerConfig(toPublicRealtimeConfig(updated));
      setSaveSuccess(successMessage(updated));
    } catch (err) {
      setSaveError(getFriendlyErrorMessage(err));
    } finally {
      inFlightRef.current = false;
      setSavingTarget(null);
    }
  };

  const resolveFlagLabel = (key: string) => {
    if (key === "realtime.enabled") return "Enable Realtime Updates";
    const match = settings?.modules.find((m) => m.key === key);
    return match?.label ?? key;
  };

  const handleGlobalToggle = (nextEnabled: boolean) => {
    void applyMutation(
      "realtime.enabled",
      { enabled: nextEnabled },
      (updated) =>
        `Updated "Enable Realtime Updates" to ${updated.enabled ? "Enabled" : "Disabled"}.`,
    );
  };

  const handleModuleToggle = (moduleKey: string, nextEnabled: boolean) => {
    void applyMutation(
      moduleKey,
      { modules: { [moduleKey]: nextEnabled } },
      () =>
        `Updated "${resolveFlagLabel(moduleKey)}" to ${nextEnabled ? "Enabled" : "Disabled"}.`,
    );
  };

  const handleBulkModules = (nextEnabled: boolean) => {
    if (!settings) return;
    const modulesPayload = Object.fromEntries(
      settings.modules.map((mod) => [mod.key, nextEnabled]),
    );
    void applyMutation(
      "bulk",
      { modules: modulesPayload },
      () =>
        nextEnabled
          ? "Enabled all realtime modules."
          : "Disabled all realtime modules.",
    );
  };

  return (
    <section
      aria-labelledby="realtime-settings-heading"
      className="ui-flex-col ui-gap-4"
    >
      <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between gap-3">
        <div className="min-w-0">
          <div className="ui-flex ui-flex-wrap ui-items-center gap-2">
            <h2
              id="realtime-settings-heading"
              className="ui-m-0 text-lg font-semibold leading-heading text-text-strong"
            >
              Realtime &amp; Live Updates
            </h2>
            <LiveStatusBadge />
          </div>
          <p className="ui-m-0 mt-1 text-sm text-text-muted">
            Control centralized Server-Sent Events (SSE) live notifications globally and per feature module without redeploying.
          </p>
        </div>
        <div className="ui-flex ui-flex-wrap ui-items-center gap-3 text-xs text-text-muted">
          {settings?.updated_at ? (
            <span>
              Updated{" "}
              <strong>{formatEventDateTime(settings.updated_at)}</strong>
            </span>
          ) : null}
          <Button
            type="button"
            size="sm"
            variant="outline"
            loading={loading}
            disabled={savingTarget !== null}
            onClick={() => void loadSettings()}
          >
            <RefreshCw className="size-ext-14" aria-hidden="true" />
            Refresh
          </Button>
        </div>
      </div>

      {saveError ? (
        <Alert tone="destructive" title="Could not save realtime settings">
          {saveError}
        </Alert>
      ) : null}
      {saveSuccess ? <Alert tone="success">{saveSuccess}</Alert> : null}

      {loading && !settings ? (
        <Card className="text-sm text-text-muted" role="status">
          Loading realtime feature flags...
        </Card>
      ) : !settings ? (
        <Card
          className="ui-flex ui-flex-wrap ui-items-center ui-justify-between gap-3 border-border-default bg-surface-muted"
          role="status"
        >
          <div className="min-w-0 text-sm text-text-muted">
            <strong className="font-semibold text-text-strong">
              Could not load realtime settings.
            </strong>{" "}
            {loadError ??
              "The server did not return centralized realtime flags."}
          </div>
          <Button
            type="button"
            size="sm"
            variant="secondary"
            onClick={() => void loadSettings()}
          >
            Try again
          </Button>
        </Card>
      ) : (
        <>
          <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
            <Card className="ui-flex-col gap-1">
              <span className="text-xs font-medium text-text-muted">
                Global Realtime
              </span>
              <div>
                <StatusPill tone={settings.enabled ? "success" : "neutral"}>
                  {settings.enabled ? "Enabled" : "Disabled"}
                </StatusPill>
              </div>
            </Card>
            <Card className="ui-flex-col gap-1">
              <span className="text-xs font-medium text-text-muted">
                Modules Enabled
              </span>
              <span className="text-lg font-semibold tabular-nums text-text-strong">
                {settings.enabled_module_count}
              </span>
            </Card>
            <Card className="ui-flex-col gap-1">
              <span className="text-xs font-medium text-text-muted">
                Modules Disabled
              </span>
              <span className="text-lg font-semibold tabular-nums text-text-strong">
                {settings.disabled_module_count}
              </span>
            </Card>
            <Card className="ui-flex-col gap-1">
              <span className="text-xs font-medium text-text-muted">
                Backend SSE Connections
              </span>
              <span className="text-lg font-semibold tabular-nums text-text-strong">
                {settings.active_connections}
              </span>
            </Card>
          </div>

          <Card className="ui-flex-col ui-gap-4">
            <div className="grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-start gap-4">
              <div className="min-w-0">
                <div className="ui-flex ui-flex-wrap ui-items-center gap-2">
                  <label
                    htmlFor="realtime-global-switch"
                    className="cursor-pointer text-base font-semibold leading-heading text-text-strong"
                  >
                    Enable Realtime Updates
                  </label>
                  <Badge tone={settings.enabled ? "ink" : "neutral"}>
                    {settings.enabled ? "Enabled" : "Disabled"}
                  </Badge>
                  {savingTarget === "realtime.enabled" ? (
                    <span className="text-xs text-text-muted" role="status">
                      Updating global switch...
                    </span>
                  ) : null}
                </div>
                <p
                  id="realtime-global-desc"
                  className="ui-m-0 mt-1 text-sm text-text-muted"
                >
                  Master switch for the entire platform. Turning this off closes all active SSE streams, stops reconnect attempts, overrides all module flags below, and keeps standard REST API loading unaffected.
                </p>
              </div>
              <input
                id="realtime-global-switch"
                type="checkbox"
                switch=""
                role="switch"
                aria-checked={settings.enabled}
                aria-describedby="realtime-global-desc"
                checked={settings.enabled}
                disabled={savingTarget !== null}
                onChange={(e) => handleGlobalToggle(e.currentTarget.checked)}
              />
            </div>

            {!settings.enabled ? (
              <div
                className="rounded-md border border-solid border-border-hairline bg-surface-muted px-3 py-2 text-xs text-text-muted"
                role="status"
              >
                Global Realtime is currently disabled. Module flags below preserve their saved preferences, but none take effect until Global Realtime is enabled.
              </div>
            ) : null}

            <div className="ui-flex ui-flex-wrap ui-items-center justify-between gap-2 border-0 border-t border-solid border-border-hairline pt-3">
              <span className="text-xs text-text-muted">
                Bulk module actions ({settings.modules.length} modules)
              </span>
              <div className="ui-flex ui-flex-wrap gap-2">
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  loading={savingTarget === "bulk"}
                  disabled={
                    savingTarget !== null || settings.disabled_module_count === 0
                  }
                  onClick={() => handleBulkModules(true)}
                >
                  Enable All Modules
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  loading={savingTarget === "bulk"}
                  disabled={
                    savingTarget !== null || settings.enabled_module_count === 0
                  }
                  onClick={() => handleBulkModules(false)}
                >
                  Disable All Modules
                </Button>
              </div>
            </div>
          </Card>

          <Card className="ui-flex-col ui-gap-3">
            <div className="ui-flex ui-flex-wrap ui-items-center justify-between gap-2">
              <h3 className="ui-m-0 text-base font-semibold text-text-strong">
                Module Feature Flags
              </h3>
              <span className="text-xs text-text-muted">
                Effective state = Global switch AND Module flag
              </span>
            </div>

            <div className="divide-y divide-border-hairline">
              {settings.modules.map((mod) => {
                const inputId = `realtime-module-${mod.key.replace(/\./g, "-")}`;
                const descId = `${inputId}-desc`;
                const isSaving = savingTarget === mod.key;
                return (
                  <div
                    key={mod.key}
                    className="grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-start gap-4 py-3 first:pt-1 last:pb-1"
                  >
                    <div className="min-w-0">
                      <div className="ui-flex ui-flex-wrap ui-items-center gap-2">
                        <label
                          htmlFor={inputId}
                          className="cursor-pointer font-medium text-text-strong"
                        >
                          {mod.label}
                        </label>
                        <code className="rounded-sm bg-surface-muted px-1.5 py-0.5 font-mono text-2xs text-text-muted">
                          {mod.key}
                        </code>
                        <Badge tone={mod.enabled ? "ink" : "outline"}>
                          {mod.enabled ? "On" : "Off"}
                        </Badge>
                        {mod.enabled && !mod.effective_enabled ? (
                          <Badge tone="neutral">Paused by global off</Badge>
                        ) : null}
                        {isSaving ? (
                          <span className="text-xs text-text-muted" role="status">
                            Updating module...
                          </span>
                        ) : null}
                      </div>
                      <p
                        id={descId}
                        className="ui-m-0 mt-1 text-xs text-text-muted"
                      >
                        {mod.description}
                      </p>
                      <div className="mt-1 text-2xs text-text-subtle">
                        {mod.updated_at
                          ? `Last changed: ${formatEventDateTime(mod.updated_at)}`
                          : "Default server configuration"}
                      </div>
                    </div>
                    <input
                      id={inputId}
                      type="checkbox"
                      switch=""
                      role="switch"
                      aria-checked={mod.enabled}
                      aria-describedby={descId}
                      checked={mod.enabled}
                      disabled={savingTarget !== null}
                      onChange={(e) =>
                        handleModuleToggle(mod.key, e.currentTarget.checked)
                      }
                    />
                  </div>
                );
              })}
            </div>
          </Card>

          {settings.recent_audits.length > 0 ? (
            <div className="ui-flex-col ui-gap-3">
              <h3 className="ui-m-0 text-base font-semibold text-text-strong">
                Realtime configuration history
              </h3>
              {mobile ? (
                <div className="ui-flex-col ui-gap-3">
                  {settings.recent_audits.map((audit) => (
                    <AdminMobileCard
                      key={audit.id}
                      title={audit.changes
                        .map(
                          (c) =>
                            `${resolveFlagLabel(c.key)} (${formatToggleTransition(c.old_value, c.new_value)})`,
                        )
                        .join(", ")}
                      subtitle={formatEventDateTime(audit.created_at)}
                      summary={
                        audit.actor_name ||
                        audit.actor_email ||
                        audit.actor_user_id
                      }
                    />
                  ))}
                </div>
              ) : (
                <AdminTableRegion label="Realtime configuration change history">
                  <Table>
                    <TableHeader>
                      <TableRow>
                        <TableHead>Flags changed</TableHead>
                        <TableHead>Changed by</TableHead>
                        <TableHead>Time</TableHead>
                      </TableRow>
                    </TableHeader>
                    <TableBody>
                      {settings.recent_audits.map((audit) => (
                        <TableRow key={audit.id}>
                          <TableCell className="whitespace-normal">
                            <ul className="ui-m-0 list-none space-y-1 p-0 text-xs">
                              {audit.changes.map((c) => (
                                <li key={`${audit.id}-${c.key}`}>
                                  <span className="font-medium text-text-strong">
                                    {resolveFlagLabel(c.key)}
                                  </span>{" "}
                                  <span className="text-text-muted">
                                    ({formatToggleTransition(c.old_value, c.new_value)})
                                  </span>
                                </li>
                              ))}
                            </ul>
                          </TableCell>
                          <TableCell className="whitespace-normal">
                            {audit.actor_name ||
                              audit.actor_email ||
                              audit.actor_user_id}
                          </TableCell>
                          <TableCell className="whitespace-normal font-mono text-xs text-text-muted">
                            {formatEventDateTime(audit.created_at)}
                          </TableCell>
                        </TableRow>
                      ))}
                    </TableBody>
                  </Table>
                </AdminTableRegion>
              )}
            </div>
          ) : null}
        </>
      )}
    </section>
  );
}

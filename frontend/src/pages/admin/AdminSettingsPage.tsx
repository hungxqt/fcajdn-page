import { useCallback, useEffect, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { AdminFeatureSwitchesSection } from "../../components/admin/AdminFeatureSwitchesSection";
import { AdminRealtimeSettingsSection } from "../../components/admin/AdminRealtimeSettingsSection";
import { AdminMultiAccountSettingsSection } from "../../components/admin/AdminMultiAccountSettingsSection";
import { useAdminMobileLayout } from "../../components/admin/useAdminMobileLayout";
import { ShieldAlert, ShieldCheck } from "lucide-react";
import {
  AdminMobileCard,
  AdminPage,
  AdminPageHeader,
  AdminTableRegion,
} from "../../components/admin/AdminPage";
import { Alert } from "../../components/ui/Alert";
import { Button } from "../../components/ui/Button";
import { Badge, Card } from "../../components/ui/Card";
import { LoadingState } from "../../components/ui/Feedback";
import { Toggle } from "../../components/ui/Toggle";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../../components/ui/shadcn/table";
import { useAuth } from "../../context/AuthContext";
import { useEventStream } from "../../hooks/useEventStream";
import {
  ApiError,
  getAdminEmailOwnershipSettings,
  updateAdminEmailOwnershipSettings,
} from "../../lib/api";
import { getFriendlyErrorMessage } from "../../lib/errors";
import { formatEventDateTime } from "../../lib/format";
import { useDocumentTitle } from "../../lib/useDocumentTitle";
import type {
  AdminEmailOwnershipSettingsView,
  EmailOwnershipPolicyKey,
} from "../../types/api";

const SETTING_LABELS: Record<EmailOwnershipPolicyKey, string> = {
  require_email_ownership_for_password_reset:
    "Require email verification for password recovery",
  require_email_ownership_for_event_emails:
    "Require email verification to receive event notifications",
  require_mfa_for_admins:
    "Require two-factor authentication (2FA) for admins",
};
const SETTING_DESCRIPTIONS: Record<EmailOwnershipPolicyKey, string> = {
  require_email_ownership_for_password_reset:
    "When on, only active, verified accounts that have proven email ownership can reset their password by email.",
  require_email_ownership_for_event_emails:
    "When on, event emails are sent only to eligible accounts that have proven email ownership.",
  require_mfa_for_admins:
    "When on, every admin account must enable two-factor authentication (TOTP) before accessing the admin area. The last active MFA-enabled admin cannot disable 2FA or be demoted.",
};
function formatToggleTransition(oldValue: boolean, newValue: boolean): string {
  return `${oldValue ? "On" : "Off"} → ${newValue ? "On" : "Off"}`;
}

export function AdminSettingsPage() {
  useDocumentTitle("Settings");
  const { refreshUser } = useAuth();
  const [settings, setSettings] =
    useState<AdminEmailOwnershipSettingsView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [savingKey, setSavingKey] = useState<EmailOwnershipPolicyKey | null>(
    null,
  );
  const [feedbackKey, setFeedbackKey] = useState<EmailOwnershipPolicyKey | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [callerMfaRequired, setCallerMfaRequired] = useState(false);
  const [saveSuccess, setSaveSuccess] = useState<string | null>(null);
  const mobile = useAdminMobileLayout();
  const reqSeqRef = useRef(0);
  const mutationSeqRef = useRef(0);
  const inFlightRef = useRef(false);
  const activeControllerRef = useRef<AbortController | null>(null);
  const settingsRef = useRef<AdminEmailOwnershipSettingsView | null>(null);
  useEffect(() => {
    settingsRef.current = settings;
  }, [settings]);

  const loadSettings = useCallback(
    async (externalSignal?: AbortSignal, options?: { silent?: boolean }) => {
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
        const res = await getAdminEmailOwnershipSettings(controller.signal);
        if (
          controller.signal.aborted ||
          reqId !== reqSeqRef.current ||
          mutationAtStart !== mutationSeqRef.current
        )
          return;
        setSettings(res);
        setLoadError(null);
      } catch (err) {
        if (err instanceof DOMException && err.name === "AbortError") return;
        if (
          !controller.signal.aborted &&
          reqId === reqSeqRef.current &&
          mutationAtStart === mutationSeqRef.current &&
          !silent
        )
          setLoadError(getFriendlyErrorMessage(err));
      } finally {
        externalSignal?.removeEventListener("abort", onExternalAbort);
        if (!controller.signal.aborted && reqId === reqSeqRef.current && !silent)
          setLoading(false);
        if (activeControllerRef.current === controller)
          activeControllerRef.current = null;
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

  useEventStream({
    module: "realtime.admin_dashboard",
    topics: ["admin:settings"],
    onEvent: () => void loadSettings(undefined, { silent: true }),
    onResync: () => void loadSettings(undefined, { silent: true }),
  });

  const handleToggle = async (key: EmailOwnershipPolicyKey) => {
    if (!settings || inFlightRef.current) return;
    inFlightRef.current = true;
    setSavingKey(key);
    setFeedbackKey(key);
    setSaveError(null);
    setCallerMfaRequired(false);
    setSaveSuccess(null);
    const nextValue = !settings[key];
    try {
      const updated = await updateAdminEmailOwnershipSettings({
        [key]: nextValue,
      });
      mutationSeqRef.current += 1;
      setSettings(updated);
      setSaveSuccess(
        `Updated "${SETTING_LABELS[key]}" to ${updated[key] ? "On" : "Off"}.`,
      );
    } catch (err) {
      if (err instanceof ApiError && err.code === "caller_mfa_required_first") {
        setCallerMfaRequired(true);
      } else {
        setSaveError(getFriendlyErrorMessage(err));
      }
      if (err instanceof ApiError && err.status === 403)
        await refreshUser().catch(() => {});
    } finally {
      inFlightRef.current = false;
      setSavingKey(null);
    }
  };

  if (loading && !settings)
    return <LoadingState label="Loading system settings..." />;
  if (!settings)
    return (
      <AdminPage>
        <AdminPageHeader
          title="Settings"
          description="Configure the system-wide email ownership verification policy."
        />
        <Alert
          tone="destructive"
          title="Could not load settings"
          action={
            <Button
              size="sm"
              variant="secondary"
              onClick={() => void loadSettings()}
            >
              Try again
            </Button>
          }
        >
          {loadError ?? "Could not read the current configuration from the server."}
        </Alert>
      </AdminPage>
    );

  const renderSetting = (key: EmailOwnershipPolicyKey) => {
    const enabled = Boolean(settings[key]);
    const saving = savingKey === key;
    const settingId =
      key === "require_email_ownership_for_password_reset"
        ? "setting-password-reset"
        : key === "require_email_ownership_for_event_emails"
          ? "setting-event-emails"
          : "setting-admin-mfa";
    return (
      <Card key={key} className="ui-flex-col ui-gap-4">
        <div className="grid min-w-0 grid-cols-[minmax(0,1fr)_auto] ui-gap-4">
          <div className="min-w-0">
            <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
              <h2
                id={`${settingId}-label`}
                className="ui-m-0 text-lg font-semibold leading-heading text-text-strong"
              >
                {SETTING_LABELS[key]}
              </h2>
              <Badge tone={enabled ? "ink" : "neutral"}>
                {enabled ? (
                  <ShieldCheck size={13} aria-hidden="true" />
                ) : (
                  <ShieldAlert size={13} aria-hidden="true" />
                )}
                <span>{enabled ? "On" : "Off"}</span>
              </Badge>
              {saving ? (
                <span className="text-xs text-text-muted" role="status">
                  Saving...
                </span>
              ) : null}
            </div>
            <p
              id={`${settingId}-desc`}
              className="ui-m-0 ui-mt-2 text-sm text-text-muted"
            >
              {SETTING_DESCRIPTIONS[key]}
            </p>
          </div>
          <Toggle
            role="switch"
            selected={enabled}
            aria-checked={enabled}
            aria-labelledby={`${settingId}-label`}
            aria-describedby={`${settingId}-desc${feedbackKey === key && !saving ? ` ${settingId}-feedback` : ""}`}
            aria-busy={saving || undefined}
            disabled={savingKey !== null}
            onClick={() => void handleToggle(key)}
            className="min-h-control-lg w-ext-48 min-w-ext-48 border-transparent bg-transparent p-0 data-[state=off]:justify-start data-[state=on]:justify-end data-[state=on]:border-transparent data-[state=on]:bg-transparent"
          >
            <span className="sr-only">{enabled ? "Turn off" : "Turn on"}</span>
            <span
              aria-hidden="true"
              className={`ui-flex ui-items-center h-control-sm w-ext-48 rounded-lg p-1 ${enabled ? "ui-justify-end bg-action-primary" : "ui-justify-start bg-surface-hover"}`}
            >
              <span className="size-6 rounded-lg border border-solid border-border-default bg-surface-base shadow-card" />
            </span>
          </Toggle>
        </div>
        {feedbackKey === key ? (
          <div id={`${settingId}-feedback`}>
            {callerMfaRequired ? (
              <Alert
                tone="warning"
                title="Enable 2FA on your account first"
                action={
                  <Button asChild size="sm" variant="secondary">
                    <Link to="/settings/notifications#mfa-security">
                      Set up 2FA now
                    </Link>
                  </Button>
                }
              >
                You must enable two-factor authentication (2FA) on your own admin
                account before requiring it for all admins.
              </Alert>
            ) : null}
            {saveError ? (
              <Alert tone="destructive" title="Could not save settings">
                {saveError}
              </Alert>
            ) : null}
            {saveSuccess ? <Alert tone="success">{saveSuccess}</Alert> : null}
          </div>
        ) : null}
        {key === "require_email_ownership_for_password_reset" ? (
          <Alert
            tone={enabled ? "info" : "warning"}
            title={enabled ? "What happens when this requirement is off" : "Security warning"}
          >
            When off, anyone who controls a registered email address can reset
            the password of that account, even if email ownership has never been
            verified.
          </Alert>
        ) : key === "require_email_ownership_for_event_emails" ? (
          <p className="ui-m-0 text-sm text-text-muted">
            Emails that were skipped earlier are not resent automatically when
            the setting changes.
          </p>
        ) : null}
      </Card>
    );
  };

  return (
    <AdminPage>
      <AdminPageHeader
        title="Settings"
        description="Manage security and email ownership verification policies. Changes are saved centrally and take effect immediately."
        meta={
          settings.updated_at ? (
            <>
              Last updated:{" "}
              <strong>{formatEventDateTime(settings.updated_at)}</strong>
            </>
          ) : undefined
        }
      />
      {renderSetting("require_email_ownership_for_password_reset")}
      {renderSetting("require_email_ownership_for_event_emails")}
      {renderSetting("require_mfa_for_admins")}
      <Card className="ui-flex-col ui-gap-3">
        <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-4">
          <div className="ui-flex-col gap-1">
            <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
              ChatOps webhooks
            </h2>
            <p className="ui-m-0 text-sm text-text-muted">
              Configure zero-PII operational alerts to Discord, Slack, and Telegram channels,
              rotate encrypted credentials, and inspect outbound delivery status.
            </p>
          </div>
          <Button asChild size="sm" variant="outline">
            <Link to="/admin/chatops">Manage ChatOps webhooks</Link>
          </Button>
        </div>
      </Card>

      <AdminFeatureSwitchesSection />
      <AdminRealtimeSettingsSection />

      <AdminMultiAccountSettingsSection />

      {settings.recent_audits.length > 0 ? (
        <section className="ui-flex-col ui-gap-4">
          <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
            Recent changes
          </h2>
          {mobile ? (
            <div className="ui-flex-col ui-gap-4">
              {settings.recent_audits.map((audit) => (
                <AdminMobileCard
                  key={audit.id}
                  title={SETTING_LABELS[audit.setting_key] ?? audit.setting_key}
                  subtitle={formatEventDateTime(audit.created_at)}
                  summary={formatToggleTransition(
                    audit.old_value,
                    audit.new_value,
                  )}
                  details={
                    audit.actor_name || audit.actor_email || audit.actor_user_id
                  }
                />
              ))}
            </div>
          ) : null}
          {!mobile ? (
            <AdminTableRegion label="Settings change history">
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>Setting</TableHead>
                    <TableHead>Change</TableHead>
                    <TableHead>Changed by</TableHead>
                    <TableHead>Time</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {settings.recent_audits.map((audit) => (
                    <TableRow key={audit.id}>
                      <TableCell className="whitespace-normal font-medium">
                        {SETTING_LABELS[audit.setting_key] ?? audit.setting_key}
                      </TableCell>
                      <TableCell>
                        {formatToggleTransition(
                          audit.old_value,
                          audit.new_value,
                        )}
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
          ) : null}
        </section>
      ) : null}
    </AdminPage>
  );
}

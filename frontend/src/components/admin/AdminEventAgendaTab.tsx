import { useCallback, useEffect, useRef, useState } from "react";
import { ChevronDown, Plus, Trash2 } from "lucide-react";
import { useRealtimeDirtyNotice } from "../../hooks/useRealtimeDirtyNotice";
import { Alert } from "../ui/Alert";
import { Button } from "../ui/Button";
import { Card } from "../ui/Card";
import { LoadingState } from "../ui/Feedback";
import { TextInput, TextareaField } from "../ui/FormFields";
import { RemoteUpdateNotice } from "../ui/RemoteUpdateNotice";
import { apiFetch } from "../../lib/api";
import { formatEventTime } from "../../lib/eventFormat";
import { extractFieldErrors, getFriendlyErrorMessage } from "../../lib/errors";
import {
  DEFAULT_DISPLAY_TIME_ZONE,
  toDatetimeLocalValue,
  toIsoUtcOrNull,
} from "../../lib/format";
import type { AdminEventView, AgendaItemView } from "../../types/api";

interface AgendaRow {
  key: string;
  startsAt: string;
  endsAt: string;
  title: string;
  description: string;
  speakerName: string;
  room: string;
}

const MAX_ITEMS = 50;

let rowSeq = 0;
const nextKey = () => `row-${(rowSeq += 1)}`;

function toRow(item: AgendaItemView, timeZone: string): AgendaRow {
  return {
    key: nextKey(),
    startsAt: toDatetimeLocalValue(item.starts_at, timeZone),
    endsAt: toDatetimeLocalValue(item.ends_at, timeZone),
    title: item.title,
    description: item.description ?? "",
    speakerName: item.speaker_name ?? "",
    room: item.room ?? "",
  };
}

/** "07:30 PM – 08:14 PM" for the collapsed row header; "--:--" while a time is missing. */
function slotTime(row: AgendaRow, timeZone: string): string {
  const fmt = (local: string) => {
    const iso = toIsoUtcOrNull(local, timeZone);
    return iso ? formatEventTime(iso) : "--:--";
  };
  return `${fmt(row.startsAt)} – ${fmt(row.endsAt)}`;
}

/** Admin editor for the event agenda: opening, breaks, networking and other non-talk slots. */
export function AdminEventAgendaTab({ event }: { event: AdminEventView }) {
  const timeZone = event.timezone || DEFAULT_DISPLAY_TIME_ZONE;
  const editable = event.status === "draft" || event.status === "published";
  const [rows, setRows] = useState<AgendaRow[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [openKeys, setOpenKeys] = useState<Set<string>>(new Set());
  const [dirty, setDirty] = useState(false);
  const hasLoadedRef = useRef(false);

  const toggleOpen = (key: string) => {
    setOpenKeys((current) => {
      const next = new Set(current);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const load = useCallback(async (silent = false) => {
    const skipSpinner = silent && hasLoadedRef.current;
    if (!skipSpinner) {
      setLoading(true);
      setLoadError(null);
    }
    try {
      const res = await apiFetch<{ data: AgendaItemView[] }>(
        `/api/v1/admin/events/${encodeURIComponent(event.id)}/agenda`,
      );
      setRows(res.data.map((item) => toRow(item, timeZone)));
      setDirty(false);
      setLoadError(null);
      hasLoadedRef.current = true;
    } catch (err) {
      if (!skipSpinner) {
        setLoadError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (!skipSpinner) setLoading(false);
    }
  }, [event.id, timeZone]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => { if (active) void load(); });
    return () => { active = false; };
  }, [load]);

  const {
    hasRemoteUpdate: hasRemoteAgendaUpdate,
    dismiss: dismissRemoteAgendaUpdate,
    markSynced: markAgendaSynced,
    syncNow: syncLatestAgenda,
  } = useRealtimeDirtyNotice({
    module: "realtime.event_details",
    topics: [`event:${event.id}:schedule`],
    enabled: Boolean(event.id),
    isDirty: dirty && !saving,
    onCleanUpdate: () => void load(true),
  });

  const update = (key: string, patch: Partial<AgendaRow>) => {
    setSaved(false);
    setDirty(true);
    setRows((current) => current.map((row) => (row.key === key ? { ...row, ...patch } : row)));
  };

  const addRow = () => {
    setSaved(false);
    setDirty(true);
    const key = nextKey();
    setOpenKeys(new Set([key]));
    setRows((current) => {
      const last = current[current.length - 1];
      const start = last?.endsAt || toDatetimeLocalValue(event.starts_at, timeZone);
      return [
        ...current,
        { key, startsAt: start, endsAt: "", title: "", description: "", speakerName: "", room: "" },
      ];
    });
  };

  const removeRow = (key: string) => {
    setSaved(false);
    setDirty(true);
    setFieldErrors({});
    setRows((current) => current.filter((row) => row.key !== key));
  };

  /** Expand every row that has a field error so the admin sees it. */
  const openRowsWithErrors = (errors: Record<string, string>) => {
    const indexes = new Set(
      Object.keys(errors)
        .map((field) => /^items\.(\d+)\./.exec(field)?.[1])
        .filter((i): i is string => i !== undefined)
        .map(Number),
    );
    if (indexes.size === 0) return;
    setOpenKeys((current) => {
      const next = new Set(current);
      rows.forEach((row, i) => {
        if (indexes.has(i)) next.add(row.key);
      });
      return next;
    });
  };

  const handleSave = async () => {
    setSaveError(null);
    setSaved(false);
    const localErrors: Record<string, string> = {};
    const items = rows.map((row, i) => {
      const startsAt = toIsoUtcOrNull(row.startsAt, timeZone);
      const endsAt = toIsoUtcOrNull(row.endsAt, timeZone);
      if (!startsAt) localErrors[`items.${i}.starts_at`] = "Enter a start time.";
      if (!endsAt) localErrors[`items.${i}.ends_at`] = "Enter an end time.";
      if (!row.title.trim()) localErrors[`items.${i}.title`] = "Enter a title.";
      return {
        starts_at: startsAt,
        ends_at: endsAt,
        title: row.title,
        description: row.description,
        speaker_name: row.speakerName,
        room: row.room,
      };
    });
    setFieldErrors(localErrors);
    if (Object.keys(localErrors).length > 0) {
      openRowsWithErrors(localErrors);
      return;
    }

    setSaving(true);
    try {
      const res = await apiFetch<{ data: AgendaItemView[] }>(
        `/api/v1/admin/events/${encodeURIComponent(event.id)}/agenda`,
        { method: "PUT", body: { items } },
      );
      setRows(res.data.map((item) => toRow(item, timeZone)));
      setOpenKeys(new Set());
      setSaved(true);
      setDirty(false);
      markAgendaSynced();
    } catch (err) {
      const errors = extractFieldErrors(err);
      setFieldErrors(errors);
      openRowsWithErrors(errors);
      setSaveError(getFriendlyErrorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  if (loading) return <LoadingState label="Loading agenda..." />;
  if (loadError) {
    return (
      <Alert tone="destructive">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
          <span>{loadError}</span>
          <Button variant="outline" size="sm" onClick={() => void load()}>Reload</Button>
        </div>
      </Alert>
    );
  }

  return (
    <div className="ui-flex ui-flex-col ui-gap-4" data-slot="admin-agenda">
      <RemoteUpdateNotice
        visible={hasRemoteAgendaUpdate}
        message="The event agenda or schedule was updated elsewhere. Your unsaved row edits were preserved."
        onSyncLatest={() => syncLatestAgenda(() => load(true))}
        onDismiss={dismissRemoteAgendaUpdate}
      />
      {editable ? <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
        <p className="ui-m-0 text-sm text-text-muted">
          Add slots like check-in, opening, breaks or networking. Approved speaker talks with a
          schedule appear on the public agenda automatically. Times use {timeZone}.
        </p>
        <Button
          variant="outline"
          size="sm"
          onClick={addRow}
          disabled={rows.length >= MAX_ITEMS}
        >
          <Plus className="size-ext-16" aria-hidden="true" />
          Add item
        </Button>
      </div> : null}

      {!editable ? (
        <p className="m-0 text-sm text-text-muted">The agenda of a {event.status} event can no longer be edited.</p>
      ) : null}
      {saveError ? <Alert tone="destructive">{saveError}</Alert> : null}
      {saved ? <Alert tone="success">Agenda saved.</Alert> : null}
      {fieldErrors.items ? <Alert tone="destructive">{fieldErrors.items}</Alert> : null}

      {rows.length === 0 ? (
        <Card compact>
          <p className="ui-m-0 text-text-muted">No agenda items yet.</p>
        </Card>
      ) : (
        <ol
          className={`m-0 max-h-112 list-none overflow-y-auto p-1 ${editable ? "grid gap-2" : "divide-y divide-border-hairline"}`}
          aria-label="Agenda items"
          tabIndex={0}
        >
          {rows.map((row, i) => {
            const err = (field: string) => fieldErrors[`items.${i}.${field}`];
            const open = openKeys.has(row.key);
            const hasError = Object.keys(fieldErrors).some((f) => f.startsWith(`items.${i}.`));
            const bodyId = `agenda-${row.key}-body`;
            const content = (
              <>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-3">
                  <button
                    type="button"
                    className="ui-flex min-h-control-sm min-w-0 flex-1 ui-items-center ui-gap-3 rounded-md text-left focus-visible:outline-hidden focus-visible:shadow-focus"
                    aria-expanded={open}
                    aria-controls={bodyId}
                    onClick={() => toggleOpen(row.key)}
                  >
                    <ChevronDown
                      className={`size-ext-16 shrink-0 text-text-muted transition-transform motion-reduce:transition-none ${open ? "rotate-180" : ""}`}
                      aria-hidden="true"
                    />
                    <span className="shrink-0 font-mono text-sm font-semibold tabular-nums text-text-strong">
                      {slotTime(row, timeZone)}
                    </span>
                    <span title={row.title} className={`min-w-0 truncate font-medium ${row.title.trim() ? "text-text-strong" : "text-text-muted"}`}>
                      {row.title.trim() || "Untitled item"}
                    </span>
                    {hasError && !open ? (
                      <span className="shrink-0 text-sm font-medium text-status-error-text">Needs fixing</span>
                    ) : null}
                  </button>
                  {editable ? <Button
                    variant="outline"
                    size="sm"
                    onClick={() => removeRow(row.key)}
                    aria-label={`Remove item ${i + 1}`}
                  >
                    <Trash2 className="size-ext-16" aria-hidden="true" />
                    Remove
                  </Button> : null}
                </div>
                {open && !editable ? (
                  <div id={bodyId} className="grid gap-1 text-sm text-text-muted wrap-anywhere">
                    <div>{row.startsAt.replace("T", " ")} – {row.endsAt.replace("T", " ")} ({timeZone})</div>
                    {row.speakerName ? <div>{row.speakerName}</div> : null}
                    {row.room ? <div>{row.room}</div> : null}
                    {row.description ? <p className="ui-m-0 whitespace-pre-wrap">{row.description}</p> : null}
                  </div>
                ) : open ? (
                  <div id={bodyId} className="ui-flex ui-flex-col ui-gap-4">
                    <div className="grid grid-cols-1 ui-gap-4 md:grid-cols-2">
                      <TextInput
                        id={`agenda-${row.key}-start`}
                        type="datetime-local"
                        label="Start time"
                        required
                        value={row.startsAt}
                        onChange={(e) => update(row.key, { startsAt: e.target.value })}
                        error={err("starts_at")}
                      />
                      <TextInput
                        id={`agenda-${row.key}-end`}
                        type="datetime-local"
                        label="End time"
                        required
                        value={row.endsAt}
                        onChange={(e) => update(row.key, { endsAt: e.target.value })}
                        error={err("ends_at")}
                      />
                    </div>
                    <TextInput
                      id={`agenda-${row.key}-title`}
                      label="Title"
                      required
                      maxLength={200}
                      value={row.title}
                      onChange={(e) => update(row.key, { title: e.target.value })}
                      error={err("title")}
                    />
                    <div className="grid grid-cols-1 ui-gap-4 md:grid-cols-2">
                      <TextInput
                        id={`agenda-${row.key}-speaker`}
                        label="Speaker (optional)"
                        maxLength={120}
                        value={row.speakerName}
                        onChange={(e) => update(row.key, { speakerName: e.target.value })}
                        error={err("speaker_name")}
                      />
                      <TextInput
                        id={`agenda-${row.key}-room`}
                        label="Room (optional)"
                        maxLength={120}
                        value={row.room}
                        onChange={(e) => update(row.key, { room: e.target.value })}
                        error={err("room")}
                      />
                    </div>
                    <TextareaField
                      id={`agenda-${row.key}-description`}
                      label="Description (optional)"
                      rows={3}
                      maxLength={2000}
                      value={row.description}
                      onChange={(e) => update(row.key, { description: e.target.value })}
                      error={err("description")}
                    />
                  </div>
                ) : null}
              </>
            );
            return (
              <li key={row.key} className={editable ? undefined : "grid gap-1 px-2 py-1.5"}>
                {editable ? <Card compact className="flex flex-col gap-2">{content}</Card> : content}
              </li>
            );
          })}
        </ol>
      )}

      {editable ? (
        <div className="ui-flex ui-justify-end">
          <Button onClick={() => void handleSave()} loading={saving}>
            Save agenda
          </Button>
        </div>
      ) : null}
    </div>
  );
}

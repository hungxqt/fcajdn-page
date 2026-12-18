import { ChevronDown } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type FocusEvent, type FormEvent, type ReactNode } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { RemoteUpdateNotice } from "../../components/ui/RemoteUpdateNotice";
import { Card } from "../../components/ui/Card";
import { Checkbox } from "../../components/ui/Checkbox";
import { MarkdownEditorField } from "../../components/ui/MarkdownEditorField";
import {
  SelectField,
  TextInput,
  TextareaField,
} from "../../components/ui/FormFields";
import { AdminPage, AdminPageHeader } from "../../components/admin/AdminPage";
import { EventBannerManager } from "../../components/admin/EventBannerManager";
import { Button } from "../../components/ui/Button";
import { Alert } from "../../components/ui/Alert";
import { LoadingState } from "../../components/ui/Feedback";
import { ApiError, apiFetch, listPublicSeries } from "../../lib/api";
import { extractFieldErrors, getFriendlyErrorMessage, readErrorNumber } from "../../lib/errors";
import {
  DEFAULT_DISPLAY_TIME_ZONE,
  toDatetimeLocalValue,
  toIsoUtcOrNull,
} from "../../lib/format";
import { countChars } from "../../lib/validation";
import { useDocumentTitle } from "../../lib/useDocumentTitle";
import { useRealtimeDirtyNotice } from "../../hooks/useRealtimeDirtyNotice";
import { useUnsavedChangesGuard } from "../../hooks/useUnsavedChangesGuard";
import type {
  AdminEventView,
  EventMutationPayload,
  EventSeriesSummaryView,
  LocationType,
} from "../../types/api";
import {
  addDuration,
  compareInstants,
  rescheduleChanges,
  scheduleOrderErrors,
  type ScheduleField,
  type ScheduleInstants,
} from "./eventFormSchedule";
import { changedEventFields } from "./eventFormPatch";

const endDurations = [
  [60, "1 h"],
  [90, "90 min"],
  [120, "2 h"],
  [null, "Custom end"],
] as const;
type EndDuration = (typeof endDurations)[number][0];

function localScheduleMoment(iso: string, timeZone: string) {
  const parts = new Intl.DateTimeFormat("en-US", {
    timeZone,
    year: "numeric",
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
    timeZoneName: "shortOffset",
  }).formatToParts(new Date(iso));
  const part = (type: Intl.DateTimeFormatPartTypes) => parts.find((value) => value.type === type)?.value;
  return {
    date: `${part("month")} ${part("day")}, ${part("year")}`,
    time: `${part("hour")}:${part("minute")}`,
    offset: part("timeZoneName"),
  };
}

function formatScheduleMoment(iso: string, zone: string) {
  const { date, time, offset } = localScheduleMoment(iso, zone);
  return `${date}, ${time} (${offset})`;
}

function scheduleSummary(start: string | null, end: string | null, zone: string) {
  if (!start || !end || compareInstants(end, start) <= 0) return "";
  const from = localScheduleMoment(start, zone);
  const to = localScheduleMoment(end, zone);
  const fromOffset = from.offset === to.offset ? "" : ` (${from.offset})`;
  const toDate = from.date === to.date ? "" : `${to.date}, `;
  const minutes = Math.floor((Date.parse(end) - Date.parse(start)) / 60_000);
  const units = [["hour", Math.floor(minutes / 60)], ["minute", minutes % 60]] as const;
  const durationParts = units.flatMap(([unit, value]) => value
    ? [new Intl.NumberFormat("en-US", { style: "unit", unit, unitDisplay: "long" }).format(value)]
    : []);
  const duration = minutes
    ? new Intl.ListFormat("en-US", { type: "conjunction" }).format(durationParts)
    : "less than a minute";
  return `The event runs ${from.date}, ${from.time}${fromOffset} to ${toDate}${to.time} (${to.offset}) for ${duration}.`;
}

function capacityFloorError(count: number) {
  return `Target capacity must be at least ${count}.`;
}

function OptionalEventFields({
  title,
  hasValue,
  summary,
  error,
  children,
}: {
  title: string;
  hasValue: boolean;
  summary?: string;
  error?: string;
  children: ReactNode;
}) {
  const details = useRef<HTMLDetailsElement>(null);

  useLayoutEffect(() => {
    if ((hasValue || error) && details.current) details.current.open = true;
  }, [hasValue, error]);

  return (
    <details ref={details} className="group rounded-md border border-solid border-border-hairline">
      <summary
        data-slot="event-form-section-toggle"
        className="flex min-h-control-md cursor-pointer list-none items-center justify-between gap-3 rounded-md px-4 py-2 font-medium text-text-strong outline-hidden hover:bg-surface-muted focus-visible:shadow-focus [&::-webkit-details-marker]:hidden"
      >
        {summary ? (
          <span className="min-w-0">
            <span>{title}</span>
            <span className="block wrap-anywhere text-sm font-normal text-text-muted">{summary}</span>
          </span>
        ) : title}
        <ChevronDown aria-hidden="true" className="size-4 shrink-0 group-open:rotate-180" />
      </summary>
      <div className="px-4 pb-4 pt-2">{children}</div>
    </details>
  );
}

export function AdminEventFormPage({ mode }: { mode: "create" | "edit" }) {
  const { eventId } = useParams<{ eventId: string }>();
  return <AdminEventForm key={mode + ":" + eventId} mode={mode} eventId={eventId} />;
}

function AdminEventForm({ mode, eventId }: { mode: "create" | "edit"; eventId?: string }) {
  const navigate = useNavigate();
  const formRef = useRef<HTMLFormElement | null>(null);
  const focusErrorsOnCommit = useRef(false);

  const [originalEvent, setOriginalEvent] = useState<AdminEventView | null>(null);
  useDocumentTitle(
    mode === "create"
      ? "Create event draft"
      : originalEvent
        ? `Edit: ${originalEvent.title}`
        : null,
    { fallbackTitle: "Edit event" },
  );
  const [originalVenueLimit, setOriginalVenueLimit] = useState<number | null>(
    null,
  );
  const [loading, setLoading] = useState(mode === "edit");
  const [loadError, setLoadError] = useState<string | null>(null);
  const [deferredRemoteUpdate, setDeferredRemoteUpdate] = useState(false);
  const [syncError, setSyncError] = useState<string | null>(null);
  const activeForm = useRef(false);
  const eventLoad = useRef<AbortController | null>(null);
  const hasLoadedEvent = useRef(false);
  const saveRevision = useRef(0);

  const [title, setTitle] = useState("");
  const [description, setDescription] = useState("");
  const [startsAt, setStartsAt] = useState("");
  const [endsAt, setEndsAt] = useState("");
  const [timezone, setTimezone] = useState(DEFAULT_DISPLAY_TIME_ZONE);
  const [locationType, setLocationType] = useState<LocationType>("in_person");
  const [venueName, setVenueName] = useState("");
  const [venueAddress, setVenueAddress] = useState("");
  const [onlineUrl, setOnlineUrl] = useState("");
  const [capacity, setCapacity] = useState("100");
  const [venueCapacityLimit, setVenueCapacityLimit] = useState("");
  const [registrationOpensAt, setRegistrationOpensAt] = useState("");
  const [registrationClosesAt, setRegistrationClosesAt] = useState("");
  const [selectionCriteriaNote, setSelectionCriteriaNote] = useState("");

  const [speakerApplicationsEnabled, setSpeakerApplicationsEnabled] =
    useState(false);
  const [speakerAppClosesAt, setSpeakerAppClosesAt] = useState("");
  const [speakerMaterialsClosesAt, setSpeakerMaterialsClosesAt] = useState("");
  const [maxSpeakers, setMaxSpeakers] = useState("");
  const [seriesId, setSeriesId] = useState("");
  const [topicTagsRaw, setTopicTagsRaw] = useState("");
  const [qaEnabled, setQaEnabled] = useState(true);
  const [qaRequireCheckIn, setQaRequireCheckIn] = useState(false);
  const [networkingDirectoryEnabled, setNetworkingDirectoryEnabled] = useState(true);
  const [liveEngagementEnabled, setLiveEngagementEnabled] = useState(true);
  const [rsvpReconfirmationEnabled, setRsvpReconfirmationEnabled] = useState(true);
  const [rsvpReconfirmationLeadHours, setRsvpReconfirmationLeadHours] = useState("48");
  const [rsvpReconfirmationAutoReleaseEnabled, setRsvpReconfirmationAutoReleaseEnabled] =
    useState(false);
  const [rsvpReconfirmationDeadlineHours, setRsvpReconfirmationDeadlineHours] =
    useState("12");
  const [reconfirmTouched, setReconfirmTouched] = useState(false);
  const [seriesList, setSeriesList] = useState<EventSeriesSummaryView[]>([]);
  const [seriesStatus, setSeriesStatus] = useState<"loading" | "ready" | "error">("loading");
  const [seriesRequest, setSeriesRequest] = useState(0);

  const [duration, setDuration] = useState<EndDuration>(null);
  const [scheduleAnchors, setScheduleAnchors] = useState<Partial<ScheduleInstants>>({});
  const [validateOrder, setValidateOrder] = useState(false);

  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [nowMs, setNowMs] = useState(() => Date.now());

  const parsedSchedule = useMemo<ScheduleInstants>(() => {
    const parse = (field: ScheduleField, value: string, saved?: string | null) =>
      value ? toIsoUtcOrNull(value, timezone, scheduleAnchors[field] ?? saved) : null;
    return {
      starts_at: parse("starts_at", startsAt, originalEvent?.starts_at),
      ends_at: parse("ends_at", endsAt, originalEvent?.ends_at),
      registration_opens_at: parse("registration_opens_at", registrationOpensAt, originalEvent?.registration_opens_at),
      registration_closes_at: parse("registration_closes_at", registrationClosesAt, originalEvent?.registration_closes_at),
      speaker_application_closes_at: parse("speaker_application_closes_at", speakerAppClosesAt, originalEvent?.speaker_application_window.closes_at),
      speaker_materials_closes_at: parse("speaker_materials_closes_at", speakerMaterialsClosesAt, originalEvent?.speaker_materials_closes_at),
    };
  }, [endsAt, originalEvent, registrationClosesAt, registrationOpensAt, scheduleAnchors, speakerAppClosesAt, speakerMaterialsClosesAt, startsAt, timezone]);
  const { starts_at: startIso, ends_at: endIso } = parsedSchedule;

  const currentSnapshot = JSON.stringify({
    title,
    description,
    startsAt,
    endsAt,
    timezone,
    locationType,
    venueName,
    venueAddress,
    onlineUrl,
    capacity,
    venueCapacityLimit,
    registrationOpensAt,
    registrationClosesAt,
    selectionCriteriaNote,
    speakerApplicationsEnabled,
    speakerAppClosesAt,
    speakerMaterialsClosesAt,
    maxSpeakers,
    seriesId,
    topicTagsRaw,
    qaEnabled,
    qaRequireCheckIn,
    networkingDirectoryEnabled,
    liveEngagementEnabled,
    rsvpReconfirmationEnabled,
    rsvpReconfirmationLeadHours,
    rsvpReconfirmationAutoReleaseEnabled,
    rsvpReconfirmationDeadlineHours,
  });

  const [baselineSnapshot, setBaselineSnapshot] = useState<string | null>(() =>
    mode === "create"
      ? JSON.stringify({
          title: "",
          description: "",
          startsAt: "",
          endsAt: "",
          timezone: DEFAULT_DISPLAY_TIME_ZONE,
          locationType: "in_person",
          venueName: "",
          venueAddress: "",
          onlineUrl: "",
          capacity: "100",
          venueCapacityLimit: "",
          registrationOpensAt: "",
          registrationClosesAt: "",
          selectionCriteriaNote: "",
          speakerApplicationsEnabled: false,
          speakerAppClosesAt: "",
          speakerMaterialsClosesAt: "",
          maxSpeakers: "",
          seriesId: "",
          topicTagsRaw: "",
          qaEnabled: true,
          qaRequireCheckIn: false,
          networkingDirectoryEnabled: true,
          liveEngagementEnabled: true,
          rsvpReconfirmationEnabled: true,
          rsvpReconfirmationLeadHours: "48",
          rsvpReconfirmationAutoReleaseEnabled: false,
          rsvpReconfirmationDeadlineHours: "12",
        })
      : null,
  );

  // A duration can select the other occurrence of an identical repeated wall time.
  const endChangedWithinRepeatedHour = originalEvent && endIso
    && compareInstants(endIso, originalEvent.ends_at) !== 0;
  const isDirty = baselineSnapshot !== null
    && (currentSnapshot !== baselineSnapshot || Boolean(endChangedWithinRepeatedHour));
  const { dialog: unsavedDialog, bypassNextNavigation } = useUnsavedChangesGuard(
    isDirty && !submitting,
  );

  const draftSnapshot = JSON.stringify([currentSnapshot, parsedSchedule]);
  const latestDraft = useRef({ snapshot: draftSnapshot, isDirty, submitting });
  useLayoutEffect(() => {
    latestDraft.current = { snapshot: draftSnapshot, isDirty, submitting };
  }, [draftSnapshot, isDirty, submitting]);

  const applyLoadedEvent = useCallback((ev: AdminEventView) => {
    setNowMs(Date.now());
    setOriginalEvent(ev);
    setDuration(null);
    setScheduleAnchors({});
    setValidateOrder(false);
    setTitle(ev.title);
    setDescription(ev.description);
    setStartsAt(
      toDatetimeLocalValue(
        ev.starts_at,
        ev.timezone || DEFAULT_DISPLAY_TIME_ZONE,
      ),
    );
    setEndsAt(
      toDatetimeLocalValue(
        ev.ends_at,
        ev.timezone || DEFAULT_DISPLAY_TIME_ZONE,
      ),
    );
    setTimezone(ev.timezone || DEFAULT_DISPLAY_TIME_ZONE);
    setLocationType(ev.location.type);
    setVenueName(ev.location.venue_name ?? "");
    setVenueAddress(ev.location.venue_address ?? "");
    setOnlineUrl(ev.location.online_url ?? "");
    setCapacity(String(ev.capacity));
    setRegistrationOpensAt(toDatetimeLocalValue(ev.registration_opens_at, ev.timezone || DEFAULT_DISPLAY_TIME_ZONE));
    setRegistrationClosesAt(
      toDatetimeLocalValue(
        ev.registration_closes_at,
        ev.timezone || DEFAULT_DISPLAY_TIME_ZONE,
      ),
    );
    setSelectionCriteriaNote(ev.selection_criteria_note ?? "");
    setSpeakerApplicationsEnabled(ev.speaker_application_window.enabled);
    setSpeakerAppClosesAt(
      toDatetimeLocalValue(
        ev.speaker_application_window.closes_at,
        ev.timezone || DEFAULT_DISPLAY_TIME_ZONE,
      ),
    );
    setSpeakerMaterialsClosesAt(
      toDatetimeLocalValue(
        ev.speaker_materials_closes_at,
        ev.timezone || DEFAULT_DISPLAY_TIME_ZONE,
      ),
    );
    setMaxSpeakers(ev.max_speakers !== null ? String(ev.max_speakers) : "");
    const loadedSeriesId = ev.series?.id ?? "";
    const loadedTagsRaw = (ev.topic_tags ?? []).join(", ");
    // The API always returns every flag; read the saved values instead of defaulting a missing
    // one to "on", which would silently re-enable a feature an organizer turned off.
    const loadedQaEnabled = ev.qa_enabled;
    const loadedQaRequireCheckIn = ev.qa_require_check_in;
    const loadedDirectoryEnabled = ev.networking_directory_enabled;
    const loadedLiveEngagementEnabled = ev.live_engagement_enabled;
    const loadedReconfirmEnabled = ev.rsvp_reconfirmation_enabled;
    const loadedLeadHours = String(ev.rsvp_reconfirmation_lead_hours);
    const loadedAutoRelease = ev.rsvp_reconfirmation_auto_release_enabled;
    const loadedDeadlineHours =
      ev.rsvp_reconfirmation_deadline_hours != null
        ? String(ev.rsvp_reconfirmation_deadline_hours)
        : "12";
    setSeriesId(loadedSeriesId);
    setTopicTagsRaw(loadedTagsRaw);
    setQaEnabled(loadedQaEnabled);
    setQaRequireCheckIn(loadedQaRequireCheckIn);
    setNetworkingDirectoryEnabled(loadedDirectoryEnabled);
    setLiveEngagementEnabled(loadedLiveEngagementEnabled);
    setRsvpReconfirmationEnabled(loadedReconfirmEnabled);
    setRsvpReconfirmationLeadHours(loadedLeadHours);
    setRsvpReconfirmationAutoReleaseEnabled(loadedAutoRelease);
    setRsvpReconfirmationDeadlineHours(loadedDeadlineHours);
    setReconfirmTouched(false);

    const resolvedVenueLimit = ev.venue_capacity_limit ?? ev.capacity;
    setOriginalVenueLimit(resolvedVenueLimit);
    setVenueCapacityLimit(String(resolvedVenueLimit));
    const tz = ev.timezone || DEFAULT_DISPLAY_TIME_ZONE;
    setBaselineSnapshot(
      JSON.stringify({
        title: ev.title,
        description: ev.description,
        startsAt: toDatetimeLocalValue(ev.starts_at, tz),
        endsAt: toDatetimeLocalValue(ev.ends_at, tz),
        timezone: tz,
        locationType: ev.location.type,
        venueName: ev.location.venue_name ?? "",
        venueAddress: ev.location.venue_address ?? "",
        onlineUrl: ev.location.online_url ?? "",
        capacity: String(ev.capacity),
        venueCapacityLimit: String(resolvedVenueLimit),
        registrationOpensAt: toDatetimeLocalValue(ev.registration_opens_at, tz),
        registrationClosesAt: toDatetimeLocalValue(ev.registration_closes_at, tz),
        selectionCriteriaNote: ev.selection_criteria_note ?? "",
        speakerApplicationsEnabled: ev.speaker_application_window.enabled,
        speakerAppClosesAt: toDatetimeLocalValue(ev.speaker_application_window.closes_at, tz),
        speakerMaterialsClosesAt: toDatetimeLocalValue(ev.speaker_materials_closes_at, tz),
        maxSpeakers: ev.max_speakers !== null ? String(ev.max_speakers) : "",
        seriesId: loadedSeriesId,
        topicTagsRaw: loadedTagsRaw,
        qaEnabled: loadedQaEnabled,
        qaRequireCheckIn: loadedQaRequireCheckIn,
        networkingDirectoryEnabled: loadedDirectoryEnabled,
        liveEngagementEnabled: loadedLiveEngagementEnabled,
        rsvpReconfirmationEnabled: loadedReconfirmEnabled,
        rsvpReconfirmationLeadHours: loadedLeadHours,
        rsvpReconfirmationAutoReleaseEnabled: loadedAutoRelease,
        rsvpReconfirmationDeadlineHours: loadedDeadlineHours,
      }),
    );
  }, [setBaselineSnapshot]);

  const reloadEventForm = useCallback(async (source: "initial" | "stream" | "manual") => {
    if (mode !== "edit" || !eventId || !activeForm.current) return false;
    const startDraft = latestDraft.current;
    if (startDraft.submitting || (source === "stream" && startDraft.isDirty)) {
      setDeferredRemoteUpdate(true);
      return false;
    }

    const revision = saveRevision.current;
    eventLoad.current?.abort();
    const controller = new AbortController();
    eventLoad.current = controller;
    const { signal } = controller;
    const initialLoad = !hasLoadedEvent.current;
    if (source === "manual") setSyncError(null);
    try {
      const ev = await apiFetch<AdminEventView>("/api/v1/admin/events/" + encodeURIComponent(eventId), { signal });
      if (signal.aborted) return false;
      const draft = latestDraft.current;
      if (
        draft.submitting || revision !== saveRevision.current
        || draft.snapshot !== startDraft.snapshot
        || (source === "stream" && draft.isDirty)
      ) {
        setDeferredRemoteUpdate(true);
        return false;
      }
      applyLoadedEvent(ev);
      hasLoadedEvent.current = true;
      setLoadError(null);
      setDeferredRemoteUpdate(false);
      setSyncError(null);
      return true;
    } catch (err) {
      if (signal.aborted) return false;
      if (initialLoad) setLoadError(getFriendlyErrorMessage(err));
      else if (source === "manual") setSyncError(getFriendlyErrorMessage(err));
      return false;
    } finally {
      if (!signal.aborted) {
        eventLoad.current = null;
        if (initialLoad) setLoading(false);
      }
    }
  }, [applyLoadedEvent, eventId, mode]);

  const {
    hasRemoteUpdate: hasRemoteEventUpdate,
    dismiss: dismissRemoteEventUpdate,
    markSynced: markEventFormSynced,
  } = useRealtimeDirtyNotice({
    module: "realtime.event_details",
    topics: eventId ? ["event:" + eventId + ":detail"] : [],
    enabled: Boolean(mode === "edit" && eventId),
    isDirty: isDirty || submitting,
    onCleanUpdate: () => { void reloadEventForm("stream"); },
  });

  useLayoutEffect(() => {
    activeForm.current = true;
    let cancelled = false;
    void Promise.resolve().then(() => {
      if (!cancelled && !eventLoad.current) void reloadEventForm("initial");
    });
    return () => {
      activeForm.current = false;
      cancelled = true;
      eventLoad.current?.abort();
      eventLoad.current = null;
    };
  }, [reloadEventForm]);

  useEffect(() => {
    const controller = new AbortController();
    listPublicSeries(false, controller.signal)
      .then((res) => {
        if (controller.signal.aborted) return;
        if (Array.isArray(res?.data)) setSeriesList(res.data);
        setSeriesStatus(Array.isArray(res?.data) ? "ready" : "error");
      })
      .catch(() => {
        if (!controller.signal.aborted) setSeriesStatus("error");
      });
    return () => controller.abort();
  }, [seriesRequest]);

  const clearFieldErrors = (...fields: string[]) => {
    setFieldErrors((previous) => {
      if (!fields.some((field) => previous[field])) return previous;
      const next = { ...previous };
      for (const field of fields) delete next[field];
      return next;
    });
  };

  const updateEndForDuration = (start: string | null, minutes: number) => {
    const end = start ? addDuration(start, minutes) : null;
    setEndsAt(toDatetimeLocalValue(end, timezone));
    setScheduleAnchors((previous) => ({ ...previous, ends_at: end }));
    clearFieldErrors("ends_at");
  };

  const changeStart = (value: string) => {
    setStartsAt(value);
    setScheduleAnchors((previous) => ({ ...previous, starts_at: null }));
    clearFieldErrors("starts_at");
    setNowMs(Date.now());
    setValidateOrder(true);
    if (duration !== null) {
      updateEndForDuration(toIsoUtcOrNull(value, timezone, originalEvent?.starts_at), duration);
    }
  };

  const changeDeadline = (field: ScheduleField, setter: (value: string) => void, value: string) => {
    setter(value);
    setScheduleAnchors((previous) => ({ ...previous, [field]: null }));
    clearFieldErrors(field);
  };

  const changeEnd = (value: string) => {
    setEndsAt(value);
    setDuration(null);
    setScheduleAnchors((previous) => ({ ...previous, ends_at: null }));
    clearFieldErrors("ends_at");
  };

  const chooseDuration = (minutes: EndDuration) => {
    setDuration(minutes);
    if (minutes !== null) updateEndForDuration(startIso, minutes);
  };

  const changeTimezone = (nextZone: string) => {
    const fields = [
      ["starts_at", startsAt, setStartsAt],
      ["ends_at", endsAt, setEndsAt],
      ["registration_opens_at", registrationOpensAt, setRegistrationOpensAt],
      ["registration_closes_at", registrationClosesAt, setRegistrationClosesAt],
      ["speaker_application_closes_at", speakerAppClosesAt, setSpeakerAppClosesAt],
      ["speaker_materials_closes_at", speakerMaterialsClosesAt, setSpeakerMaterialsClosesAt],
    ] as const;
    if (fields.some(([key, value]) => value && !parsedSchedule[key])) {
      setFieldErrors({ timezone: "Fix the invalid times before changing the time zone." });
      return;
    }
    for (const [key, , setter] of fields) setter(toDatetimeLocalValue(parsedSchedule[key], nextZone));
    setScheduleAnchors(parsedSchedule);
    setTimezone(nextZone);
    setNowMs(Date.now());
    setFieldErrors({});
  };

  const originalPublishedStart = originalEvent?.status === "published" ? originalEvent.starts_at : null;
  useEffect(() => {
    if (!originalPublishedStart) return;
    const nextBoundary = [originalPublishedStart, startIso]
      .map((iso) => iso ? Date.parse(iso) : 0)
      .filter((time) => time > nowMs)
      .sort((a, b) => a - b)[0];
    if (nextBoundary === undefined) return;
    const timeout = window.setTimeout(
      () => setNowMs(Date.now()),
      Math.min(Math.max(0, nextBoundary - Date.now()), 2_147_483_647),
    );
    return () => window.clearTimeout(timeout);
  }, [originalPublishedStart, startIso, nowMs]);

  const capacityLockedByStartedEvent = Boolean(originalPublishedStart
    && Date.parse(originalPublishedStart) <= nowMs
    && (!startIso || Date.parse(startIso) <= nowMs));
  const registeredCount = originalEvent?.registered_count ?? null;
  const belowRegisteredCount = registeredCount !== null && !capacityLockedByStartedEvent
    && capacity.trim() !== "" && Number(capacity) < registeredCount;

  // Create ignores speaker deadlines. Edit sends them only while CFP is enabled.
  const orderErrors = scheduleOrderErrors(parsedSchedule, timezone, mode === "edit" && speakerApplicationsEnabled);
  const errors = validateOrder ? { ...orderErrors, ...fieldErrors } : fieldErrors;

  const checkScheduleOnBlur = (event: FocusEvent<HTMLFormElement>) => {
    const group = (event.target as HTMLElement).closest('[data-slot="date-time"]');
    if (!group || (event.relatedTarget instanceof Node && group.contains(event.relatedTarget))) return;
    setValidateOrder(true);
  };

  const effectiveZone = timezone.trim() || DEFAULT_DISPLAY_TIME_ZONE;
  const summary = scheduleSummary(startIso, endIso, effectiveZone);
  const location: EventMutationPayload["location"] = {
    type: locationType,
    venue_name: locationType === "online" ? null : venueName.trim() || null,
    venue_address: locationType === "online" ? null : venueAddress.trim() || null,
    online_url: locationType === "in_person" ? null : onlineUrl.trim() || null,
  };
  const scheduleChanges = summary
    ? rescheduleChanges(originalEvent, startIso, endIso, effectiveZone, location, nowMs)
    : [];

  const openSummary = parsedSchedule.registration_opens_at
    ? `Opens ${formatScheduleMoment(parsedSchedule.registration_opens_at, effectiveZone)}`
    : registrationOpensAt ? "Check opening time" : "Opens on publication";
  const closeSummary = parsedSchedule.registration_closes_at
    ? `Closes ${formatScheduleMoment(parsedSchedule.registration_closes_at, effectiveZone)}`
    : registrationClosesAt ? "Check deadline" : "Closes at event start";
  const registrationError = [errors.registration_opens_at, errors.registration_closes_at]
    .filter(Boolean).join("\n");
  const seriesError = errors.series_id || errors.topic_tags;
  const participationError = errors.rsvp_reconfirmation_lead_hours || errors.rsvp_reconfirmation_deadline_hours;
  const speakerSummary = [
    parsedSchedule.speaker_application_closes_at && `Proposals close ${formatScheduleMoment(parsedSchedule.speaker_application_closes_at, effectiveZone)}`,
    parsedSchedule.speaker_materials_closes_at && `Slides due ${formatScheduleMoment(parsedSchedule.speaker_materials_closes_at, effectiveZone)}`,
  ].filter(Boolean).join(" · ");
  const speakerError = [errors.speaker_application_closes_at, errors.speaker_materials_closes_at, errors.max_speakers]
    .filter(Boolean).join("\n");

  const changeSpeakerApplications = (enabled: boolean) => {
    setSpeakerApplicationsEnabled(enabled);
    if (!enabled) clearFieldErrors("speaker_application_closes_at", "speaker_materials_closes_at", "max_speakers");
  };

  useLayoutEffect(() => {
    if (!focusErrorsOnCommit.current) return;
    focusErrorsOnCommit.current = false;

    const invalidFields = formRef.current?.querySelectorAll<HTMLElement>(
      '[aria-invalid="true"]',
    );
    if (!invalidFields?.length) return;

    for (const field of invalidFields) {
      let section = field.closest("details");
      while (section) {
        section.open = true;
        section = section.parentElement?.closest("details") ?? null;
      }
    }
    const field = invalidFields[0];
    const time =
      field instanceof HTMLInputElement && field.type === "date" && field.value
        ? field.parentElement?.querySelector<HTMLInputElement>(
            'input[type="text"][aria-invalid="true"]',
          )
        : null;
    (time ?? field).focus();
  }, [fieldErrors]);

  const showSubmitErrors = (errors: Record<string, string>, hasOrderErrors = false) => {
    focusErrorsOnCommit.current = hasOrderErrors || Object.keys(errors).length > 0;
    setFieldErrors(errors);
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    const errs: Record<string, string> = {};

    const cleanTitle = title.trim();
    if (cleanTitle.length < 3 || cleanTitle.length > 200) {
      errs.title = "Event title must be 3 to 200 characters.";
    }
    const cleanDesc = description.trim();
    const descLen = countChars(cleanDesc);
    if (descLen < 1 || descLen > 20000) {
      errs.description = "Event description must be 1 to 20000 characters.";
    }

    if (!startIso) {
      errs.starts_at =
        "Select a valid start time that is not duplicated or skipped by a daylight saving change.";
    }
    if (!endIso) {
      errs.ends_at =
        "Select a valid end time that is not duplicated or skipped by a daylight saving change.";
    }

    const capNum =
      capacityLockedByStartedEvent && originalEvent
        ? originalEvent.capacity
        : Number(capacity);
    if (!Number.isInteger(capNum) || capNum < 1 || capNum > 100000) {
      errs.capacity = "Capacity must be a whole number from 1 to 100000.";
    } else if (!capacityLockedByStartedEvent && registeredCount !== null && capNum < registeredCount) {
      errs.capacity = capacityFloorError(registeredCount);
    }

    let venueLimitNum: number | null = null;
    if (!capacityLockedByStartedEvent && venueCapacityLimit.trim() !== "") {
      const parsedLimit = Number(venueCapacityLimit.trim());
      if (
        !Number.isInteger(parsedLimit) ||
        parsedLimit < 1 ||
        parsedLimit > 100000
      ) {
        errs.venue_capacity_limit =
          "Venue capacity limit must be a whole number from 1 to 100000.";
      } else if (Number.isInteger(capNum) && capNum > parsedLimit) {
        errs.venue_capacity_limit = "Venue limit cannot be lower than the event capacity.";
      } else {
        venueLimitNum = parsedLimit;
      }
    }

    if (
      (locationType === "in_person" || locationType === "hybrid") &&
      !venueName.trim()
    ) {
      errs.venue_name = "Enter a venue name.";
    }
    if (
      (locationType === "online" || locationType === "hybrid") &&
      !onlineUrl.trim()
    ) {
      errs.online_url = "Enter an online link.";
    }

    let maxSpeakersNum: number | null = null;
    if (speakerApplicationsEnabled && maxSpeakers.trim() !== "") {
      const parsed = Number(maxSpeakers.trim());
      if (!Number.isInteger(parsed) || parsed < 1 || parsed > 1000) {
        errs.max_speakers = "Maximum speakers must be from 1 to 1000.";
      } else {
        maxSpeakersNum = parsed;
      }
    }

    if (registrationOpensAt && !parsedSchedule.registration_opens_at) {
      errs.registration_opens_at = "Time is invalid or ambiguous in the selected time zone.";
    }
    if (registrationClosesAt && !parsedSchedule.registration_closes_at) {
      errs.registration_closes_at = "Time is invalid or ambiguous in the selected time zone.";
    }
    if (speakerApplicationsEnabled && speakerAppClosesAt && !parsedSchedule.speaker_application_closes_at) {
      errs.speaker_application_closes_at = "Time is invalid or ambiguous in the selected time zone.";
    }
    const reconfirmationPolicyLocked = Boolean(
      mode === "edit" && originalEvent?.rsvp_reconfirmation_sent_at && scheduleChanges.length === 0,
    );
    const parsedLeadHours = Number(rsvpReconfirmationLeadHours.trim());
    const parsedDeadlineHours = Number(rsvpReconfirmationDeadlineHours.trim());
    if (!reconfirmationPolicyLocked && rsvpReconfirmationEnabled) {
      if (!Number.isInteger(parsedLeadHours) || parsedLeadHours < 12 || parsedLeadHours > 168) {
        errs.rsvp_reconfirmation_lead_hours = "Lead time must be a whole number from 12 to 168 hours.";
      } else if (rsvpReconfirmationAutoReleaseEnabled) {
        if (
          !Number.isInteger(parsedDeadlineHours) ||
          parsedDeadlineHours < 2 ||
          parsedDeadlineHours > 48
        ) {
          errs.rsvp_reconfirmation_deadline_hours =
            "Auto-release cutoff must be a whole number from 2 to 48 hours.";
        } else if (parsedDeadlineHours > parsedLeadHours - 12) {
          errs.rsvp_reconfirmation_deadline_hours =
            "Auto-release cutoff must leave at least 12 hours after the confirmation prompt is sent.";
        }
      }
    }
    if (speakerApplicationsEnabled && speakerMaterialsClosesAt && !parsedSchedule.speaker_materials_closes_at) {
      errs.speaker_materials_closes_at = "Time is invalid or ambiguous in the selected time zone.";
    }

    const hasOrderErrors = Object.keys(orderErrors).length > 0;
    setValidateOrder(true);
    showSubmitErrors(errs, hasOrderErrors);
    if (hasOrderErrors || Object.keys(errs).length > 0 || !startIso || !endIso) return;

    // Edits keep hidden settings as saved: turning speaker proposals off leaves their deadlines and
    // speaker limit in place for when they are turned back on.
    const sendSpeakerSettings = speakerApplicationsEnabled || mode === "create";
    const payload: EventMutationPayload = {
      title: cleanTitle,
      description: cleanDesc,
      starts_at: startIso,
      ends_at: endIso,
      timezone: effectiveZone,
      location,
      capacity: capNum,
      registration_opens_at: parsedSchedule.registration_opens_at,
      registration_closes_at: parsedSchedule.registration_closes_at,
      selection_criteria_note: selectionCriteriaNote.trim() || null,
      speaker_applications_enabled: speakerApplicationsEnabled,
      ...(sendSpeakerSettings
        ? {
            speaker_application_closes_at: speakerApplicationsEnabled ? parsedSchedule.speaker_application_closes_at : null,
            speaker_materials_closes_at: speakerApplicationsEnabled ? parsedSchedule.speaker_materials_closes_at : null,
            max_speakers: speakerApplicationsEnabled ? maxSpeakersNum : null,
          }
        : {}),
      series_id: seriesId || null,
      topic_tags: Array.from(
        new Set(
          topicTagsRaw
            .split(",")
            .map((t) => t.trim())
            .filter(Boolean),
        ),
      ),
      qa_enabled: qaEnabled,
      // Kept while Q&A is off, so turning Q&A back on restores the organizer's check-in rule.
      qa_require_check_in: qaRequireCheckIn,
      networking_directory_enabled: networkingDirectoryEnabled,
      live_engagement_enabled: liveEngagementEnabled,
      ...(reconfirmationPolicyLocked
        ? {}
        : {
            rsvp_reconfirmation_enabled: rsvpReconfirmationEnabled,
            rsvp_reconfirmation_lead_hours: rsvpReconfirmationEnabled ? parsedLeadHours : undefined,
            rsvp_reconfirmation_auto_release_enabled: rsvpReconfirmationEnabled
              ? rsvpReconfirmationAutoReleaseEnabled
              : false,
            rsvp_reconfirmation_deadline_hours:
              rsvpReconfirmationEnabled && rsvpReconfirmationAutoReleaseEnabled
                ? parsedDeadlineHours
                : null,
          }),
    };

    if (mode === "create" && venueLimitNum !== null) {
      payload.venue_capacity_limit = venueLimitNum;
    } else if (mode === "edit" && !capacityLockedByStartedEvent && originalEvent) {
      if (venueLimitNum !== originalVenueLimit) {
        payload.venue_capacity_limit = venueLimitNum;
      }
    }

    saveRevision.current += 1;
    latestDraft.current = { ...latestDraft.current, submitting: true };
    setSubmitting(true);
    try {
      const saved =
        mode === "create"
          ? await apiFetch<AdminEventView>("/api/v1/admin/events", {
              method: "POST",
              body: payload,
            })
          : await apiFetch<AdminEventView>(
              `/api/v1/admin/events/${encodeURIComponent(eventId!)}`,
              {
                method: "PATCH",
                body: originalEvent ? changedEventFields(payload, originalEvent) : payload,
              },
            );
      if (!activeForm.current) return;
      markEventFormSynced();
      bypassNextNavigation();
      navigate(`/admin/events/${saved.id}`);
    } catch (err) {
      if (!activeForm.current) return;
      const apiFieldErrors = extractFieldErrors(err);
      if (err instanceof ApiError && err.code === "capacity_below_registrations") {
        const count = readErrorNumber(err.errors, "registered_count");
        if (count !== null) {
          setOriginalEvent((event) => event ? { ...event, registered_count: count } : event);
          apiFieldErrors.capacity = capacityFloorError(count);
        }
      }
      showSubmitErrors(apiFieldErrors);
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      latestDraft.current = { ...latestDraft.current, submitting: false };
      setSubmitting(false);
    }
  };

  if (loading) {
    return <LoadingState label="Loading event..." />;
  }

  if (loadError) {
    return <Alert tone="destructive">{loadError}</Alert>;
  }

  const backHref =
    mode === "edit" && eventId ? `/admin/events/${eventId}` : "/admin/events";
  // The API accepts edits to draft and published events only (`invalid_state_transition`).
  const editLocked = mode === "edit" && (originalEvent?.status === "completed" || originalEvent?.status === "cancelled");

  return (
    <AdminPage>
      <div className="ui-flex-col ui-gap-2">
        <Button asChild variant="outline" size="sm" className="w-fit">
          <Link to={backHref}>← Back</Link>
        </Button>
        <AdminPageHeader
          title={mode === "create" ? "Create event draft" : "Edit event"}
        />
      </div>

      <RemoteUpdateNotice
        visible={hasRemoteEventUpdate || deferredRemoteUpdate}
        message="This event was modified elsewhere while you were editing. Your unsaved changes were preserved."
        onSyncLatest={async () => {
          if (await reloadEventForm("manual")) markEventFormSynced();
        }}
        onDismiss={() => {
          dismissRemoteEventUpdate();
          setDeferredRemoteUpdate(false);
          setSyncError(null);
        }}
      />
      {syncError ? <Alert tone="destructive" title="Could not sync event">{syncError}</Alert> : null}

      {editLocked ? (
        <Alert tone="info" title={originalEvent?.status === "completed" ? "This event is completed" : "This event is canceled"}>
          Its details and feature switches can no longer be changed. Recap, recording, photos and
          resources stay editable from the event page.
        </Alert>
      ) : null}

      {mode === "edit" && originalEvent ? (
        <EventBannerManager
          event={originalEvent}
          onEventUpdated={setOriginalEvent}
        />
      ) : null}

      <Card>
        <form
          ref={formRef}
          className="ui-flex-col ui-gap-4"
          onSubmit={handleSubmit}
          onBlur={checkScheduleOnBlur}
          noValidate
        >
          {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

          <TextInput
            id="ev-title"
            label="Event name"
            required
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            error={fieldErrors.title}
          />

          <MarkdownEditorField
            id="ev-description"
            label="Event description"
            required
            maxLength={20000}
            rows={5}
            value={description}
            onChange={setDescription}
            error={fieldErrors.description}
          />

          <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">Schedule</h2>
          <p id="ev-schedule-zone" className="ui-m-0 text-sm text-text-muted">
            Time zone <span className="font-mono wrap-anywhere">{effectiveZone}</span>. Previews use the 24-hour clock.
          </p>
          <div className="grid grid-cols-1 ui-gap-6 lg:grid-cols-3">
            <TextInput
              id="ev-starts-at"
              aria-describedby="ev-schedule-zone"
              type="datetime-local"
              step="any"
              label="Start time"
              required
              value={startsAt}
              onChange={(e) => changeStart(e.target.value)}
              error={errors.starts_at}
            />

            <TextInput
              id="ev-ends-at"
              aria-describedby="ev-schedule-zone"
              type="datetime-local"
              step="any"
              label="End time"
              required
              value={endsAt}
              onChange={(e) => changeEnd(e.target.value)}
              error={errors.ends_at}
            />

            <SelectField
              id="ev-timezone"
              label="Event time zone"
              hint="Entered times use this time zone. Changing it keeps the same moment in time."
              value={timezone}
              onChange={(e) => changeTimezone(e.target.value)}
              error={fieldErrors.timezone}
            >
              <option value="Asia/Ho_Chi_Minh">Asia/Ho_Chi_Minh (GMT+7)</option>
              {![
                "Asia/Ho_Chi_Minh",
                "UTC",
                "Asia/Tokyo",
                "Asia/Singapore",
                "America/Los_Angeles",
              ].includes(timezone) && (
                <option value={timezone}>{timezone}</option>
              )}
              <option value="UTC">UTC</option>
              <option value="Asia/Tokyo">Asia/Tokyo (GMT+9)</option>
              <option value="Asia/Singapore">Asia/Singapore (GMT+8)</option>
              <option value="America/Los_Angeles">America/Los_Angeles</option>
            </SelectField>
          </div>

          {startIso ? (
            <div role="group" aria-label="End duration" className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
              <span className="ui-text-sm font-medium text-text-default">End duration</span>
              {endDurations.map(([minutes, label]) => (
                <Button
                  key={label}
                  size="md"
                  className="min-h-control-lg px-3"
                  variant={duration === minutes ? "secondary" : "outline"}
                  aria-pressed={duration === minutes}
                  onClick={() => chooseDuration(minutes)}
                >
                  {label}
                </Button>
              ))}
            </div>
          ) : null}
          <div role="status" aria-label="Schedule summary" data-slot="schedule-summary" className="ui-text-sm text-text-subtle empty:absolute">
            {summary}
          </div>

          <OptionalEventFields
            title="Registration window"
            summary={`${openSummary} · ${closeSummary}`}
            hasValue={Boolean(registrationOpensAt || registrationClosesAt)}
            error={registrationError}
          >
            <p id="ev-registration-zone" className="mb-3 mt-0 text-sm text-text-muted">
              Time zone <span className="font-mono wrap-anywhere">{effectiveZone}</span>
            </p>
            <div className="grid grid-cols-1 ui-gap-6 md:grid-cols-2">
              <TextInput
                id="ev-reg-open"
                aria-describedby="ev-registration-zone"
                type="datetime-local"
                step="any"
                label="Registration opens (optional)"
                value={registrationOpensAt}
                onChange={(e) => changeDeadline("registration_opens_at", setRegistrationOpensAt, e.target.value)}
                error={errors.registration_opens_at}
              />
              <TextInput
                id="ev-reg-close"
                aria-describedby="ev-registration-zone"
                type="datetime-local"
                step="any"
                label="Registration deadline (optional)"
                value={registrationClosesAt}
                onChange={(e) => changeDeadline("registration_closes_at", setRegistrationClosesAt, e.target.value)}
                error={errors.registration_closes_at}
              />
            </div>
          </OptionalEventFields>

          <hr className="m-0 border-0 border-t border-solid border-border-hairline" />

          <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
            Location &amp; capacity
          </h2>

          {capacityLockedByStartedEvent ? (
            <Alert tone="info">
              Event has started. You can only edit general details or move the start
              time into the future before changing capacity.
            </Alert>
          ) : null}

          <div className="grid grid-cols-1 ui-gap-6 lg:grid-cols-3">
            <SelectField
              id="ev-location-type"
              label="Format"
              value={locationType}
              onChange={(e) => {
                const nextType = e.target.value as LocationType;
                setLocationType(nextType);
                if (mode === "create" && !reconfirmTouched) {
                  setRsvpReconfirmationEnabled(nextType !== "online");
                }
              }}
            >
              <option value="in_person">In person</option>
              <option value="online">Online</option>
              <option value="hybrid">Hybrid</option>
            </SelectField>

            <div className="ui-flex-col ui-gap-1">
              <TextInput
                id="ev-capacity"
                type="number"
                min={1}
                max={100000}
                label="Target capacity"
                required
                disabled={capacityLockedByStartedEvent}
                value={capacity}
                onChange={(e) => {
                  setCapacity(e.target.value);
                  clearFieldErrors("capacity");
                }}
                error={fieldErrors.capacity ?? (belowRegisteredCount ? capacityFloorError(registeredCount) : undefined)}
                hint="Advisory target for attendee selection. Applications remain pending until an admin reviews them."
                aria-describedby={registeredCount !== null ? "ev-capacity-registered" : undefined}
              />
              {registeredCount !== null ? (
                <p id="ev-capacity-registered" className="ui-m-0 ui-text-xs text-text-subtle">
                  Registered {registeredCount} · Target must be at least {registeredCount}
                </p>
              ) : null}
            </div>

            <TextInput
              id="ev-venue-limit"
              type="number"
              min={1}
              max={100000}
              label="Venue capacity limit (optional)"
              placeholder="No separate limit"
              disabled={capacityLockedByStartedEvent}
              value={venueCapacityLimit}
              onChange={(e) => setVenueCapacityLimit(e.target.value)}
              error={fieldErrors.venue_capacity_limit}
              hint="Advisory room limit. Applications above this limit require explicit admin confirmation."
            />
          </div>


          {locationType !== "online" ? (
            <div className="grid grid-cols-1 ui-gap-6 md:grid-cols-2">
              <TextInput
                id="ev-venue-name"
                label="Venue name"
                required
                value={venueName}
                onChange={(e) => setVenueName(e.target.value)}
                error={fieldErrors.venue_name}
              />
              <TextInput
                id="ev-venue-address"
                label="Address"
                value={venueAddress}
                onChange={(e) => setVenueAddress(e.target.value)}
                error={fieldErrors.venue_address}
              />
            </div>
          ) : null}

          {locationType !== "in_person" ? (
            <TextInput
              id="ev-online-url"
              type="url"
              label="Online attendance link"
              required
              placeholder="https://meet.example.com/room"
              value={onlineUrl}
              onChange={(e) => setOnlineUrl(e.target.value)}
              error={fieldErrors.online_url}
              hint="Only shown to registered attendees, approved speakers, and admins."
            />
          ) : null}

          <TextareaField
            id="ev-selection-criteria"
            label="Selection criteria shown to applicants (optional)"
            rows={3}
            maxLength={2000}
            value={selectionCriteriaNote}
            onChange={(e) => setSelectionCriteriaNote(e.target.value)}
            error={fieldErrors.selection_criteria_note}
            hint="Explain how attendee applications will be reviewed."
          />

          <OptionalEventFields
            title="Participation options"
            summary="Q&A, live reactions, networking and RSVP reconfirmation"
            hasValue={false}
            error={participationError}
          >
            <div className="grid gap-4">
              <div className="ui-flex ui-flex-col ui-gap-3">
                <label className="ui-flex ui-items-center ui-gap-3 text-sm font-medium text-text-default">
                  <input
                    type="checkbox"
                    data-slot="checkbox"
                    className="size-7 shrink-0 appearance-none rounded-xs border border-solid border-border-default bg-surface-base shadow-ring outline-none checked:border-action-primary checked:bg-action-primary focus-visible:shadow-focus"
                    checked={qaEnabled}
                    onChange={(e) => setQaEnabled(e.target.checked)}
                  />
                  Enable live event &amp; session Q&amp;A
                </label>
                {qaEnabled ? (
                  <label className="ui-flex ui-items-center ui-gap-3 pl-6 text-sm font-medium text-text-default">
                    <input
                      type="checkbox"
                      data-slot="checkbox"
                      className="size-7 shrink-0 appearance-none rounded-xs border border-solid border-border-default bg-surface-base shadow-ring outline-none checked:border-action-primary checked:bg-action-primary focus-visible:shadow-focus"
                      checked={qaRequireCheckIn}
                      onChange={(e) => setQaRequireCheckIn(e.target.checked)}
                    />
                    Require event check-in before posting Q&amp;A questions
                  </label>
                ) : null}
                <label className="ui-flex ui-items-center ui-gap-3 text-sm font-medium text-text-default">
                  <input
                    type="checkbox"
                    data-slot="checkbox"
                    className="size-7 shrink-0 appearance-none rounded-xs border border-solid border-border-default bg-surface-base shadow-ring outline-none checked:border-action-primary checked:bg-action-primary focus-visible:shadow-focus"
                    checked={liveEngagementEnabled}
                    onChange={(e) => setLiveEngagementEnabled(e.target.checked)}
                  />
                  Enable live reactions and presence
                </label>
                <label className="ui-flex ui-items-center ui-gap-3 text-sm font-medium text-text-default">
                  <input
                    type="checkbox"
                    data-slot="checkbox"
                    className="size-7 shrink-0 appearance-none rounded-xs border border-solid border-border-default bg-surface-base shadow-ring outline-none checked:border-action-primary checked:bg-action-primary focus-visible:shadow-focus"
                    checked={networkingDirectoryEnabled}
                    onChange={(e) => setNetworkingDirectoryEnabled(e.target.checked)}
                  />
                  Enable opt-in Attendee Networking Directory
                </label>
              </div>

              <div className="ui-flex ui-flex-col ui-gap-3">
                <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
                  RSVP reconfirmation
                </h2>
                {mode === "edit" && originalEvent?.rsvp_reconfirmation_sent_at && scheduleChanges.length === 0 ? (
                  <Alert tone="info">
                    RSVP reconfirmation requests have already been sent for the current schedule, so timing settings are locked unless you reschedule the event.
                  </Alert>
                ) : null}
                <div className="ui-flex ui-items-center ui-gap-3 text-sm font-medium text-text-default">
                  <Checkbox
                    id="ev-rsvp-reconfirmation-enabled"
                    checked={rsvpReconfirmationEnabled}
                    disabled={Boolean(mode === "edit" && originalEvent?.rsvp_reconfirmation_sent_at && scheduleChanges.length === 0)}
                    onCheckedChange={(checked) => {
                      setReconfirmTouched(true);
                      setRsvpReconfirmationEnabled(checked === true);
                      clearFieldErrors("rsvp_reconfirmation_lead_hours", "rsvp_reconfirmation_deadline_hours");
                    }}
                  />
                  <label htmlFor="ev-rsvp-reconfirmation-enabled">
                    Ask approved attendees to confirm their attendance before the event
                  </label>
                </div>
                {rsvpReconfirmationEnabled ? (
                  <div className="ui-flex ui-flex-col ui-gap-3 pl-0 sm:pl-6">
                    <TextInput
                      id="ev-rsvp-lead-hours"
                      type="number"
                      min={12}
                      max={168}
                      label="Send confirmation prompt (hours before start)"
                      disabled={Boolean(mode === "edit" && originalEvent?.rsvp_reconfirmation_sent_at && scheduleChanges.length === 0)}
                      value={rsvpReconfirmationLeadHours}
                      onChange={(e) => {
                        setRsvpReconfirmationLeadHours(e.target.value);
                        clearFieldErrors("rsvp_reconfirmation_lead_hours", "rsvp_reconfirmation_deadline_hours");
                      }}
                      error={fieldErrors.rsvp_reconfirmation_lead_hours}
                      hint="Sent 12 to 168 hours before event start (default 48h). Non-responders keep their seats unless auto-release is enabled below."
                    />
                    <OptionalEventFields
                      title="Opt-in auto-release (advanced, optional)"
                      hasValue={Boolean(rsvpReconfirmationAutoReleaseEnabled || fieldErrors.rsvp_reconfirmation_deadline_hours)}
                      error={fieldErrors.rsvp_reconfirmation_deadline_hours}
                    >
                      <div className="ui-flex ui-flex-col ui-gap-3">
                        <Alert tone="warning">
                          Safest default is off. When enabled, attendees who have not confirmed before the cutoff have their registrations automatically canceled and tickets invalidated so pending applicants can attend.
                        </Alert>
                        <div className="ui-flex ui-items-center ui-gap-3 text-sm font-medium text-text-default">
                          <Checkbox
                            id="ev-rsvp-auto-release-enabled"
                            checked={rsvpReconfirmationAutoReleaseEnabled}
                            disabled={Boolean(mode === "edit" && originalEvent?.rsvp_reconfirmation_sent_at && scheduleChanges.length === 0)}
                            onCheckedChange={(checked) => {
                              setRsvpReconfirmationAutoReleaseEnabled(checked === true);
                              clearFieldErrors("rsvp_reconfirmation_deadline_hours");
                            }}
                          />
                          <label htmlFor="ev-rsvp-auto-release-enabled">
                            Automatically release unconfirmed seats after deadline
                          </label>
                        </div>
                        {rsvpReconfirmationAutoReleaseEnabled ? (
                          <TextInput
                            id="ev-rsvp-deadline-hours"
                            type="number"
                            min={2}
                            max={48}
                            label="Auto-release cutoff (hours before start)"
                            disabled={Boolean(mode === "edit" && originalEvent?.rsvp_reconfirmation_sent_at && scheduleChanges.length === 0)}
                            value={rsvpReconfirmationDeadlineHours}
                            onChange={(e) => {
                              setRsvpReconfirmationDeadlineHours(e.target.value);
                              clearFieldErrors("rsvp_reconfirmation_deadline_hours");
                            }}
                            error={fieldErrors.rsvp_reconfirmation_deadline_hours}
                            hint="Between 2 and 48 hours before start, leaving at least 12 hours after the confirmation prompt is sent."
                          />
                        ) : null}
                      </div>
                    </OptionalEventFields>
                  </div>
                ) : null}
              </div>
            </div>
          </OptionalEventFields>

          <div className="ui-flex-col ui-gap-2">
            <OptionalEventFields
              title="Series &amp; tags"
              hasValue={Boolean(seriesId || topicTagsRaw.trim())}
              error={seriesError}
            >
              <div className="grid grid-cols-1 ui-gap-4 sm:grid-cols-2">
                <div className="ui-flex-col ui-gap-2">
                  <SelectField
                    id="ev-series"
                    label="Event series (optional)"
                    error={fieldErrors.series_id}
                    value={seriesId}
                    onChange={(e) => setSeriesId(e.target.value)}
                  >
                    <option value="">Standalone event (no series)</option>
                    {seriesList.map((series) => (
                      <option key={series.id} value={series.id}>
                        {series.title}
                      </option>
                    ))}
                    {originalEvent?.series &&
                    !seriesList.some((s) => s.id === originalEvent.series?.id) ? (
                      <option value={originalEvent.series.id}>
                        {originalEvent.series.title}
                      </option>
                    ) : null}
                  </SelectField>
                  {seriesStatus === "loading" ? (
                    <p role="status" className="ui-m-0 ui-text-sm text-text-subtle">Loading series…</p>
                  ) : null}
                  {seriesStatus === "error" ? (
                    <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                      <p role="alert" className="ui-m-0 ui-text-sm text-status-error-text">Could not load series</p>
                      <Button
                        size="sm"
                        variant="outline"
                        onClick={() => {
                          setSeriesStatus("loading");
                          setSeriesRequest((previous) => previous + 1);
                        }}
                      >
                        Retry
                      </Button>
                    </div>
                  ) : null}
                </div>

                <TextInput
                  id="ev-topic-tags"
                  label="Topic tags (optional)"
                  placeholder="rust, serverless, k8s"
                  value={topicTagsRaw}
                  onChange={(e) => setTopicTagsRaw(e.target.value)}
                  error={fieldErrors.topic_tags}
                  hint="Comma-separated tags for series & subscription matching."
                />
              </div>
            </OptionalEventFields>
          </div>

          <div className="ui-flex ui-items-center ui-gap-3 text-sm font-medium text-text-default">
            <Checkbox
              id="speaker-applications-enabled"
              checked={speakerApplicationsEnabled}
              onCheckedChange={(checked) => changeSpeakerApplications(checked === true)}
            />
            <label htmlFor="speaker-applications-enabled">
              Allow users to submit speaker proposals for this event
            </label>
          </div>

          {speakerApplicationsEnabled || speakerError ? (
            <OptionalEventFields
              title="Speaker settings"
              summary={speakerSummary || undefined}
              hasValue={Boolean(speakerAppClosesAt || speakerMaterialsClosesAt || maxSpeakers)}
              error={speakerError}
            >
              <p id="ev-speaker-zone" className="mb-3 mt-0 text-sm text-text-muted">
                Time zone <span className="font-mono wrap-anywhere">{effectiveZone}</span>
              </p>
              <div className="grid grid-cols-1 ui-gap-6 lg:grid-cols-3">
                <TextInput
                  id="ev-spk-close"
                  aria-describedby="ev-speaker-zone"
                  type="datetime-local"
                  step="any"
                  label="Speaker proposal deadline"
                  value={speakerAppClosesAt}
                  onChange={(e) => changeDeadline("speaker_application_closes_at", setSpeakerAppClosesAt, e.target.value)}
                  error={errors.speaker_application_closes_at}
                  hint="Leave blank to stay open until the event starts."
                />
                <TextInput
                  id="ev-mat-close"
                  aria-describedby="ev-speaker-zone"
                  type="datetime-local"
                  step="any"
                  label="Slide submission and edit deadline"
                  value={speakerMaterialsClosesAt}
                  onChange={(e) => changeDeadline("speaker_materials_closes_at", setSpeakerMaterialsClosesAt, e.target.value)}
                  error={errors.speaker_materials_closes_at}
                  hint="Defaults to the event start."
                />
                <TextInput
                  id="ev-max-speakers"
                  type="number"
                  min={1}
                  max={1000}
                  label="Maximum approved speakers"
                  placeholder="No limit"
                  value={maxSpeakers}
                  onChange={(e) => setMaxSpeakers(e.target.value)}
                  error={fieldErrors.max_speakers}
                />
              </div>
            </OptionalEventFields>
          ) : null}

          {scheduleChanges.length > 0 ? (
            <Alert tone="info">
              <div className="ui-flex-col ui-gap-2">
                <p className="ui-m-0 font-medium">Saving will queue a schedule-change notice to registrants.</p>
                <dl className="ui-m-0 ui-flex-col ui-gap-2">
                  {scheduleChanges.map(({ label, saved, proposed }) => (
                    <div key={label} className="wrap-anywhere">
                      <dt className="font-medium">{label}</dt>
                      <dd className="ui-m-0">
                        <span className="sr-only">Saved </span>{saved}
                        <span aria-hidden="true"> → </span>
                        <span className="sr-only">. New </span>{proposed}
                      </dd>
                    </div>
                  ))}
                </dl>
              </div>
            </Alert>
          ) : null}
          <div className="grid ui-gap-2 sm:flex sm:flex-wrap sm:justify-end">
            <Button asChild variant="secondary" size="lg">
              <Link to={backHref}>Cancel</Link>
            </Button>
            <Button type="submit" size="lg" loading={submitting} disabled={editLocked}>
              {mode === "create" ? "Create event draft" : "Save changes"}
            </Button>
          </div>
        </form>
      </Card>
      {unsavedDialog}
    </AdminPage>
  );
}

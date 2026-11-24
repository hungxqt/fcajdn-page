import { useEffect, useRef, useState, type FormEvent } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { Card } from "../../components/ui/Card";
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
import { apiFetch, listPublicSeries } from "../../lib/api";
import { extractFieldErrors, getFriendlyErrorMessage } from "../../lib/errors";
import {
  DEFAULT_DISPLAY_TIME_ZONE,
  toDatetimeLocalValue,
  toIsoUtcOrNull,
} from "../../lib/format";
import { countChars } from "../../lib/validation";
import { useDocumentTitle } from "../../lib/useDocumentTitle";
import { useUnsavedChangesGuard } from "../../hooks/useUnsavedChangesGuard";
import type {
  AdminEventView,
  EventMutationPayload,
  EventSeriesSummaryView,
  EventView,
  LocationType,
} from "../../types/api";

export function AdminEventFormPage({ mode }: { mode: "create" | "edit" }) {
  const { eventId } = useParams<{ eventId: string }>();
  const navigate = useNavigate();
  const formRef = useRef<HTMLFormElement | null>(null);

  const [originalEvent, setOriginalEvent] = useState<EventView | null>(null);
  useDocumentTitle(
    mode === "create"
      ? "Create event"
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
  const [seriesList, setSeriesList] = useState<EventSeriesSummaryView[]>([]);

  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [nowMs, setNowMs] = useState(() => Date.now());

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
        })
      : null,
  );

  const isDirty =
    baselineSnapshot !== null && currentSnapshot !== baselineSnapshot;
  const { dialog: unsavedDialog, bypassNextNavigation } = useUnsavedChangesGuard(
    isDirty && !submitting,
  );

  useEffect(() => {
    if (mode !== "edit" || !eventId) return;
    let active = true;
    const encodedId = encodeURIComponent(eventId);
    apiFetch<AdminEventView>(`/api/v1/admin/events/${encodedId}`)
      .then((ev) => {
        if (!active) return;
        setNowMs(Date.now());
        setOriginalEvent(ev);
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
        const loadedQaEnabled = ev.qa_enabled ?? true;
        const loadedQaRequireCheckIn = ev.qa_require_check_in ?? false;
        setSeriesId(loadedSeriesId);
        setTopicTagsRaw(loadedTagsRaw);
        setQaEnabled(loadedQaEnabled);
        setQaRequireCheckIn(loadedQaRequireCheckIn);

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
          }),
        );
      })
      .catch((err) => {
        if (active) setLoadError(getFriendlyErrorMessage(err));
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [mode, eventId]);

  useEffect(() => {
    const controller = new AbortController();
    listPublicSeries(false, controller.signal)
      .then((res) => {
        if (!controller.signal.aborted && Array.isArray(res?.data)) {
          setSeriesList(res.data);
        }
      })
      .catch(() => undefined);
    return () => controller.abort();
  }, []);

  const changeTimezone = (nextZone: string) => {
    const fields = [
      [startsAt, setStartsAt, originalEvent?.starts_at],
      [endsAt, setEndsAt, originalEvent?.ends_at],
      [
        registrationOpensAt,
        setRegistrationOpensAt,
        originalEvent?.registration_opens_at,
      ],
      [
        registrationClosesAt,
        setRegistrationClosesAt,
        originalEvent?.registration_closes_at,
      ],
      [
        speakerAppClosesAt,
        setSpeakerAppClosesAt,
        originalEvent?.speaker_application_window.closes_at,
      ],
      [
        speakerMaterialsClosesAt,
        setSpeakerMaterialsClosesAt,
        originalEvent?.speaker_materials_closes_at,
      ],
    ] as const;
    const instants = fields.map(([value, , original]) =>
      value ? toIsoUtcOrNull(value, timezone, original) : null,
    );
    if (fields.some(([value], index) => value && !instants[index])) {
      setFieldErrors({
        timezone: "Fix the invalid times before changing the time zone.",
      });
      return;
    }
    fields.forEach(([, setter], index) =>
      setter(toDatetimeLocalValue(instants[index], nextZone)),
    );
    setTimezone(nextZone);
    setFieldErrors({});
  };

  const parsedStartPreviewIso = startsAt
    ? toIsoUtcOrNull(startsAt, timezone, originalEvent?.starts_at)
    : null;
  const nowCheckMs = nowMs;
  const eventAlreadyStarted =
    mode === "edit" &&
    originalEvent?.status === "published" &&
    Boolean(originalEvent.starts_at) &&
    new Date(originalEvent.starts_at).getTime() <= nowCheckMs;
  const rescheduledToFuture = Boolean(
    parsedStartPreviewIso &&
      new Date(parsedStartPreviewIso).getTime() > nowCheckMs,
  );
  const capacityLockedByStartedEvent =
    eventAlreadyStarted && !rescheduledToFuture;


  const focusFirstInvalidField = () => {
    window.setTimeout(() => {
      formRef.current
        ?.querySelector<HTMLElement>('[aria-invalid="true"]')
        ?.focus();
    }, 0);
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

    const startIso = toIsoUtcOrNull(
      startsAt,
      timezone,
      originalEvent?.starts_at,
    );
    const endIso = toIsoUtcOrNull(endsAt, timezone, originalEvent?.ends_at);
    if (!startIso) {
      errs.starts_at =
        "Select a valid start time that is not duplicated or skipped by a daylight saving change.";
    }
    if (!endIso) {
      errs.ends_at =
        "Select a valid end time that is not duplicated or skipped by a daylight saving change.";
    }
    if (startIso && endIso && new Date(endIso) <= new Date(startIso)) {
      errs.ends_at = "End time must be after start time.";
    }

    const lockedOnSubmit =
      mode === "edit" &&
      originalEvent?.status === "published" &&
      Boolean(originalEvent.starts_at) &&
      new Date(originalEvent.starts_at).getTime() <= Date.now() &&
      !(startIso && new Date(startIso).getTime() > Date.now());

    const capNum =
      lockedOnSubmit && originalEvent
        ? originalEvent.capacity
        : Number(capacity);
    if (!Number.isInteger(capNum) || capNum < 1 || capNum > 100000) {
      errs.capacity = "Capacity must be a whole number from 1 to 100000.";
    }

    let venueLimitNum: number | null = null;
    if (!lockedOnSubmit && venueCapacityLimit.trim() !== "") {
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
    if (maxSpeakers.trim() !== "") {
      const parsed = Number(maxSpeakers.trim());
      if (!Number.isInteger(parsed) || parsed < 1 || parsed > 1000) {
        errs.max_speakers = "Maximum speakers must be from 1 to 1000.";
      } else {
        maxSpeakersNum = parsed;
      }
    }

    for (const [key, value, original] of [
      [
        "registration_closes_at",
        registrationClosesAt,
        originalEvent?.registration_closes_at,
      ],
      ...(speakerApplicationsEnabled
        ? [
            [
              "speaker_application_closes_at",
              speakerAppClosesAt,
              originalEvent?.speaker_application_window.closes_at,
            ],
            [
              "speaker_materials_closes_at",
              speakerMaterialsClosesAt,
              originalEvent?.speaker_materials_closes_at,
            ],
          ]
        : []),
    ]) {
      if (value && !toIsoUtcOrNull(value, timezone, original)) {
        errs[key!] =
          "Time is invalid or ambiguous in the selected time zone.";
      }
    }

    setFieldErrors(errs);
    if (Object.keys(errs).length > 0 || !startIso || !endIso) {
      focusFirstInvalidField();
      return;
    }

    const payload: EventMutationPayload = {
      title: cleanTitle,
      description: cleanDesc,
      starts_at: startIso,
      ends_at: endIso,
      timezone: timezone.trim() || DEFAULT_DISPLAY_TIME_ZONE,
      location: {
        type: locationType,
        venue_name: locationType === "online" ? null : venueName.trim() || null,
        venue_address:
          locationType === "online" ? null : venueAddress.trim() || null,
        online_url:
          locationType === "in_person" ? null : onlineUrl.trim() || null,
      },
      capacity: capNum,
      registration_opens_at: toIsoUtcOrNull(
        registrationOpensAt,
        timezone,
        originalEvent?.registration_opens_at,
      ),
      registration_closes_at: toIsoUtcOrNull(
        registrationClosesAt,
        timezone,
        originalEvent?.registration_closes_at,
      ),
      selection_criteria_note: selectionCriteriaNote.trim() || null,
      speaker_applications_enabled: speakerApplicationsEnabled,
      speaker_application_closes_at: speakerApplicationsEnabled
        ? toIsoUtcOrNull(
            speakerAppClosesAt,
            timezone,
            originalEvent?.speaker_application_window.closes_at,
          )
        : null,
      speaker_materials_closes_at: speakerApplicationsEnabled
        ? toIsoUtcOrNull(
            speakerMaterialsClosesAt,
            timezone,
            originalEvent?.speaker_materials_closes_at,
          )
        : null,
      max_speakers: speakerApplicationsEnabled ? maxSpeakersNum : null,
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
      qa_require_check_in: qaEnabled ? qaRequireCheckIn : false,
    };

    if (mode === "create" && venueLimitNum !== null) {
      payload.venue_capacity_limit = venueLimitNum;
    } else if (mode === "edit" && !lockedOnSubmit && originalEvent) {
      if (venueLimitNum !== originalVenueLimit) {
        payload.venue_capacity_limit = venueLimitNum;
      }
    }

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
                body: payload,
              },
            );
      bypassNextNavigation();
      navigate(`/admin/events/${saved.id}`);
    } catch (err) {
      const apiFieldErrors = extractFieldErrors(err);
      setFieldErrors(apiFieldErrors);
      setErrorMsg(getFriendlyErrorMessage(err));
      if (Object.keys(apiFieldErrors).length > 0) {
        focusFirstInvalidField();
      }
    } finally {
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

  return (
    <AdminPage>
      <div className="ui-flex-col ui-gap-2">
        <Button asChild variant="outline" size="sm" className="w-fit">
          <Link to={backHref}>← Back</Link>
        </Button>
        <AdminPageHeader
          title={mode === "create" ? "Create event" : "Edit event"}
        />
      </div>

      {mode === "edit" && originalEvent ? (
        <EventBannerManager
          event={originalEvent}
          onEventUpdated={setOriginalEvent}
        />
      ) : null}

      <Card>
        <form
          ref={formRef}
          className="ui-flex-col ui-gap-6"
          onSubmit={handleSubmit}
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
            rows={8}
            value={description}
            onChange={setDescription}
            error={fieldErrors.description}
          />

          <div className="grid grid-cols-1 ui-gap-6 lg:grid-cols-3">
            <TextInput
              id="ev-starts-at"
              type="datetime-local"
              step="any"
              label="Start time"
              required
              value={startsAt}
              onChange={(e) => {
                setNowMs(Date.now());
                setStartsAt(e.target.value);
              }}
              error={fieldErrors.starts_at}
            />

            <TextInput
              id="ev-ends-at"
              type="datetime-local"
              step="any"
              label="End time"
              required
              value={endsAt}
              onChange={(e) => setEndsAt(e.target.value)}
              error={fieldErrors.ends_at}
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
              onChange={(e) => setLocationType(e.target.value as LocationType)}
            >
              <option value="in_person">In person</option>
              <option value="online">Online</option>
              <option value="hybrid">Hybrid</option>
            </SelectField>

            <TextInput
              id="ev-capacity"
              type="number"
              min={1}
              max={100000}
              label="Target capacity"
              required
              disabled={capacityLockedByStartedEvent}
              value={capacity}
              onChange={(e) => setCapacity(e.target.value)}
              error={fieldErrors.capacity}
              hint="Advisory target for attendee selection. Applications remain pending until an admin reviews them."
            />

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

          <div className="grid grid-cols-1 ui-gap-6 md:grid-cols-2">
            <TextInput
              id="ev-reg-open"
              type="datetime-local"
              step="any"
              label="Registration opens (optional)"
              value={registrationOpensAt}
              onChange={(e) => setRegistrationOpensAt(e.target.value)}
              error={fieldErrors.registration_opens_at}
            />
            <TextInput
              id="ev-reg-close"
              type="datetime-local"
              step="any"
              label="Registration deadline (optional)"
              value={registrationClosesAt}
              onChange={(e) => setRegistrationClosesAt(e.target.value)}
              error={fieldErrors.registration_closes_at}
            />
          </div>

          <TextareaField
            id="ev-selection-criteria"
            label="Selection criteria shown to applicants (optional)"
            rows={3}
            maxLength={2000}
            value={selectionCriteriaNote}
            onChange={(e) => setSelectionCriteriaNote(e.target.value)}
            hint="Explain how attendee applications will be reviewed."
          />

          <div className="grid grid-cols-1 ui-gap-4 sm:grid-cols-2">
            <SelectField
              id="ev-series"
              label="Event series (optional)"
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
          </div>

          <hr className="m-0 border-0 border-t border-solid border-border-hairline" />

          <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
            Speaker settings (call for proposals)
          </h2>

          <label className="ui-flex ui-items-center ui-gap-3 text-sm font-medium text-text-default">
            <input
              type="checkbox"
              data-slot="checkbox"
              className="size-7 shrink-0 appearance-none rounded-xs border border-solid border-border-default bg-surface-base shadow-ring outline-none checked:border-action-primary checked:bg-action-primary focus-visible:shadow-focus"
              checked={speakerApplicationsEnabled}
              onChange={(event) =>
                setSpeakerApplicationsEnabled(event.target.checked)
              }
            />
            <span>
              Allow users to submit speaker proposals for this event
            </span>
          </label>

          {speakerApplicationsEnabled ? (
            <div className="grid grid-cols-1 ui-gap-6 lg:grid-cols-3">
              <TextInput
                id="ev-spk-close"
                type="datetime-local"
                step="any"
                label="Speaker proposal deadline"
                value={speakerAppClosesAt}
                onChange={(e) => setSpeakerAppClosesAt(e.target.value)}
                error={fieldErrors.speaker_application_closes_at}
                hint="Leave blank to stay open until the event starts."
              />
              <TextInput
                id="ev-mat-close"
                type="datetime-local"
                step="any"
                label="Slide submission and edit deadline"
                value={speakerMaterialsClosesAt}
                onChange={(e) => setSpeakerMaterialsClosesAt(e.target.value)}
                error={fieldErrors.speaker_materials_closes_at}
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
          ) : null}

          <div className="ui-flex ui-flex-wrap ui-justify-end ui-gap-2">
            <Button asChild variant="secondary">
              <Link to={backHref}>Cancel</Link>
            </Button>
            <Button type="submit" size="lg" loading={submitting}>
              {mode === "create" ? "Create event draft" : "Save changes"}
            </Button>
          </div>
        </form>
      </Card>
      {unsavedDialog}
    </AdminPage>
  );
}

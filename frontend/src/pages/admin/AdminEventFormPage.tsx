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
import { apiFetch } from "../../lib/api";
import { extractFieldErrors, getFriendlyErrorMessage } from "../../lib/errors";
import {
  DEFAULT_DISPLAY_TIME_ZONE,
  toDatetimeLocalValue,
  toIsoUtcOrNull,
} from "../../lib/format";
import { countChars } from "../../lib/validation";
import type {
  AdminEventCapacityView,
  AdminEventView,
  EventMutationPayload,
  EventView,
  LocationType,
} from "../../types/api";

export function AdminEventFormPage({ mode }: { mode: "create" | "edit" }) {
  const { eventId } = useParams<{ eventId: string }>();
  const navigate = useNavigate();
  const formRef = useRef<HTMLFormElement | null>(null);

  const [originalEvent, setOriginalEvent] = useState<EventView | null>(null);
  const [originalVenueLimit, setOriginalVenueLimit] = useState<number | null>(
    null,
  );
  const [activeExtraCapacity, setActiveExtraCapacity] = useState(0);
  const [generalRegisteredCount, setGeneralRegisteredCount] = useState(0);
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
  const [capacityChangeReason, setCapacityChangeReason] = useState("");
  const [registrationClosesAt, setRegistrationClosesAt] = useState("");
  const [cancellationDeadline, setCancellationDeadline] = useState("");

  const [speakerApplicationsEnabled, setSpeakerApplicationsEnabled] =
    useState(false);
  const [speakerAppClosesAt, setSpeakerAppClosesAt] = useState("");
  const [speakerMaterialsClosesAt, setSpeakerMaterialsClosesAt] = useState("");
  const [maxSpeakers, setMaxSpeakers] = useState("");

  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [nowMs, setNowMs] = useState(() => Date.now());

  useEffect(() => {
    if (mode !== "edit" || !eventId) return;
    let active = true;
    const encodedId = encodeURIComponent(eventId);
    Promise.all([
      apiFetch<AdminEventView>(`/api/v1/events/${encodedId}`),
      apiFetch<AdminEventCapacityView>(
        `/api/v1/admin/events/${encodedId}/capacity`,
      ).catch(() => null),
    ])
      .then(([ev, capView]) => {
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
        setRegistrationClosesAt(
          toDatetimeLocalValue(
            ev.registration_closes_at,
            ev.timezone || DEFAULT_DISPLAY_TIME_ZONE,
          ),
        );
        setCancellationDeadline(
          toDatetimeLocalValue(
            ev.cancellation_deadline,
            ev.timezone || DEFAULT_DISPLAY_TIME_ZONE,
          ),
        );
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

        const hasValidCapView = Boolean(
          capView && typeof capView.base_capacity === "number",
        );
        const resolvedVenueLimit = hasValidCapView
          ? capView!.venue_capacity_limit
          : (ev.venue_capacity_limit ?? null);
        setOriginalVenueLimit(resolvedVenueLimit);
        setVenueCapacityLimit(
          resolvedVenueLimit !== null ? String(resolvedVenueLimit) : "",
        );
        setActiveExtraCapacity(
          hasValidCapView
            ? capView!.allocated_extra_count + capView!.consumed_extra_count
            : (ev.allocated_extra_count ?? 0) +
                (ev.extra_registered_count ?? 0),
        );
        setGeneralRegisteredCount(
          hasValidCapView
            ? capView!.general_registered_count
            : (ev.general_registered_count ?? ev.registered_count),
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

  const changeTimezone = (nextZone: string) => {
    const fields = [
      [startsAt, setStartsAt, originalEvent?.starts_at],
      [endsAt, setEndsAt, originalEvent?.ends_at],
      [
        registrationClosesAt,
        setRegistrationClosesAt,
        originalEvent?.registration_closes_at,
      ],
      [
        cancellationDeadline,
        setCancellationDeadline,
        originalEvent?.cancellation_deadline,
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
        timezone: "Hãy sửa thời gian không hợp lệ trước khi đổi múi giờ.",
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

  const trimmedVenueInput = venueCapacityLimit.trim();
  const draftVenueLimitNum =
    trimmedVenueInput === "" ? null : Number(trimmedVenueInput);
  const draftCapacityNum = Number(capacity);
  const hasCapacityOrVenueChange =
    mode === "edit" &&
    Boolean(originalEvent) &&
    !capacityLockedByStartedEvent &&
    (draftCapacityNum !== originalEvent!.capacity ||
      draftVenueLimitNum !== originalVenueLimit);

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
      errs.title = "Tiêu đề sự kiện cần từ 3 đến 200 ký tự.";
    }
    const cleanDesc = description.trim();
    const descLen = countChars(cleanDesc);
    if (descLen < 1 || descLen > 20000) {
      errs.description = "Mô tả sự kiện cần từ 1 đến 20000 ký tự.";
    }

    const startIso = toIsoUtcOrNull(
      startsAt,
      timezone,
      originalEvent?.starts_at,
    );
    const endIso = toIsoUtcOrNull(endsAt, timezone, originalEvent?.ends_at);
    if (!startIso) {
      errs.starts_at =
        "Vui lòng chọn thời gian bắt đầu hợp lệ, không trùng hoặc thiếu giờ do đổi giờ mùa hè.";
    }
    if (!endIso) {
      errs.ends_at =
        "Vui lòng chọn thời gian kết thúc hợp lệ, không trùng hoặc thiếu giờ do đổi giờ mùa hè.";
    }
    if (startIso && endIso && new Date(endIso) <= new Date(startIso)) {
      errs.ends_at = "Thời gian kết thúc phải sau thời gian bắt đầu.";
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
      errs.capacity = "Sức chứa phải là số nguyên từ 1 đến 100000.";
    } else if (
      mode === "edit" &&
      !lockedOnSubmit &&
      capNum < generalRegisteredCount
    ) {
      errs.capacity = `Sức chứa thường không được thấp hơn số người tham dự thường đã xác nhận (${generalRegisteredCount}).`;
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
          "Trần sức chứa địa điểm phải là số nguyên từ 1 đến 100000.";
      } else if (
        Number.isInteger(capNum) &&
        capNum + activeExtraCapacity > parsedLimit
      ) {
        errs.venue_capacity_limit = `Trần sức chứa địa điểm (${parsedLimit}) không được nhỏ hơn tổng sức chứa hiệu lực (${capNum + activeExtraCapacity}).`;
      } else {
        venueLimitNum = parsedLimit;
      }
    }

    const cleanReason = capacityChangeReason.trim();
    if (
      !lockedOnSubmit &&
      cleanReason.length > 0 &&
      countChars(cleanReason) > 500
    ) {
      errs.capacity_change_reason = "Lý do thay đổi sức chứa tối đa 500 ký tự.";
    }

    if (
      (locationType === "in_person" || locationType === "hybrid") &&
      !venueName.trim()
    ) {
      errs.venue_name = "Vui lòng nhập tên địa điểm.";
    }
    if (
      (locationType === "online" || locationType === "hybrid") &&
      !onlineUrl.trim()
    ) {
      errs.online_url = "Vui lòng nhập liên kết trực tuyến.";
    }

    let maxSpeakersNum: number | null = null;
    if (maxSpeakers.trim() !== "") {
      const parsed = Number(maxSpeakers.trim());
      if (!Number.isInteger(parsed) || parsed < 1 || parsed > 1000) {
        errs.max_speakers = "Số diễn giả tối đa phải từ 1 đến 1000.";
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
      [
        "cancellation_deadline",
        cancellationDeadline,
        originalEvent?.cancellation_deadline,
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
          "Thời gian không hợp lệ hoặc không xác định duy nhất trong múi giờ đã chọn.";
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
      registration_closes_at: toIsoUtcOrNull(
        registrationClosesAt,
        timezone,
        originalEvent?.registration_closes_at,
      ),
      cancellation_deadline: toIsoUtcOrNull(
        cancellationDeadline,
        timezone,
        originalEvent?.cancellation_deadline,
      ),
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
    };

    if (mode === "create" && venueLimitNum !== null) {
      payload.venue_capacity_limit = venueLimitNum;
    } else if (mode === "edit" && !lockedOnSubmit && originalEvent) {
      if (venueLimitNum !== originalVenueLimit) {
        payload.venue_capacity_limit = venueLimitNum;
      }
      if (
        (capNum !== originalEvent.capacity ||
          venueLimitNum !== originalVenueLimit) &&
        cleanReason.length > 0
      ) {
        payload.capacity_change_reason = cleanReason;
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
    return <LoadingState label="Đang tải thông tin sự kiện..." />;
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
          <Link to={backHref}>← Quay lại</Link>
        </Button>
        <AdminPageHeader
          title={mode === "create" ? "Tạo sự kiện mới" : "Chỉnh sửa sự kiện"}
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
            label="Tên sự kiện"
            required
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            error={fieldErrors.title}
          />

          <MarkdownEditorField
            id="ev-description"
            label="Mô tả chi tiết sự kiện"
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
              label="Thời gian bắt đầu"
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
              label="Thời gian kết thúc"
              required
              value={endsAt}
              onChange={(e) => setEndsAt(e.target.value)}
              error={fieldErrors.ends_at}
            />

            <SelectField
              id="ev-timezone"
              label="Múi giờ sự kiện"
              hint="Các giờ nhập dùng múi giờ này. Đổi lựa chọn giữ nguyên thời điểm diễn ra."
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
            Địa điểm &amp; Sức chứa
          </h2>

          {capacityLockedByStartedEvent ? (
            <Alert tone="info">
              Sự kiện đã bắt đầu — chỉ có thể sửa thông tin chung hoặc dời giờ
              bắt đầu sang tương lai trước khi đổi sức chứa.
            </Alert>
          ) : null}

          <div className="grid grid-cols-1 ui-gap-6 lg:grid-cols-3">
            <SelectField
              id="ev-location-type"
              label="Hình thức tổ chức"
              value={locationType}
              onChange={(e) => setLocationType(e.target.value as LocationType)}
            >
              <option value="in_person">Trực tiếp (In-person)</option>
              <option value="online">Trực tuyến (Online)</option>
              <option value="hybrid">Kết hợp (Hybrid)</option>
            </SelectField>

            <TextInput
              id="ev-capacity"
              type="number"
              min={1}
              max={100000}
              label="Sức chứa tối đa"
              required
              disabled={capacityLockedByStartedEvent}
              value={capacity}
              onChange={(e) => setCapacity(e.target.value)}
              error={fieldErrors.capacity}
              hint="Sức chứa thường (công khai)."
            />

            <TextInput
              id="ev-venue-limit"
              type="number"
              min={1}
              max={100000}
              label="Trần sức chứa địa điểm (tùy chọn)"
              placeholder="Không giới hạn riêng"
              disabled={capacityLockedByStartedEvent}
              value={venueCapacityLimit}
              onChange={(e) => setVenueCapacityLimit(e.target.value)}
              error={fieldErrors.venue_capacity_limit}
              hint="Giới hạn vật lý tối đa (gồm cả suất bổ sung đích danh)."
            />
          </div>

          {hasCapacityOrVenueChange ? (
            <TextareaField
              id="ev-capacity-reason"
              label="Lý do thay đổi sức chứa"
              rows={2}
              placeholder="VD: Mở thêm khu vực ghế phụ dãy sau..."
              value={capacityChangeReason}
              onChange={(e) => setCapacityChangeReason(e.target.value)}
              error={fieldErrors.capacity_change_reason}
              hint="Tùy chọn (tối đa 500 ký tự). Được ghi nhận vào nhật ký kiểm toán sức chứa."
            />
          ) : null}

          {locationType !== "online" ? (
            <div className="grid grid-cols-1 ui-gap-6 md:grid-cols-2">
              <TextInput
                id="ev-venue-name"
                label="Tên địa điểm"
                required
                value={venueName}
                onChange={(e) => setVenueName(e.target.value)}
                error={fieldErrors.venue_name}
              />
              <TextInput
                id="ev-venue-address"
                label="Địa chỉ cụ thể"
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
              label="Liên kết tham dự trực tuyến"
              required
              placeholder="https://meet.example.com/room"
              value={onlineUrl}
              onChange={(e) => setOnlineUrl(e.target.value)}
              error={fieldErrors.online_url}
              hint="Chỉ hiển thị cho người đã đăng ký tham dự, diễn giả được duyệt và Admin."
            />
          ) : null}

          <div className="grid grid-cols-1 ui-gap-6 md:grid-cols-2">
            <TextInput
              id="ev-reg-close"
              type="datetime-local"
              step="any"
              label="Hạn đóng đăng ký tham dự (tùy chọn)"
              value={registrationClosesAt}
              onChange={(e) => setRegistrationClosesAt(e.target.value)}
              error={fieldErrors.registration_closes_at}
            />
            <TextInput
              id="ev-cancel-close"
              type="datetime-local"
              step="any"
              label="Hạn chót hủy đăng ký (tùy chọn)"
              value={cancellationDeadline}
              onChange={(e) => setCancellationDeadline(e.target.value)}
              error={fieldErrors.cancellation_deadline}
            />
          </div>

          <hr className="m-0 border-0 border-t border-solid border-border-hairline" />

          <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
            Cấu hình diễn giả (Call for Speakers)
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
              Cho phép người dùng gửi đề xuất diễn giả cho sự kiện này
            </span>
          </label>

          {speakerApplicationsEnabled ? (
            <div className="grid grid-cols-1 ui-gap-6 lg:grid-cols-3">
              <TextInput
                id="ev-spk-close"
                type="datetime-local"
                step="any"
                label="Hạn đóng nộp đề xuất diễn giả"
                value={speakerAppClosesAt}
                onChange={(e) => setSpeakerAppClosesAt(e.target.value)}
                error={fieldErrors.speaker_application_closes_at}
                hint="Để trống sẽ tự mở tới lúc sự kiện bắt đầu."
              />
              <TextInput
                id="ev-mat-close"
                type="datetime-local"
                step="any"
                label="Hạn chót nộp & sửa slide"
                value={speakerMaterialsClosesAt}
                onChange={(e) => setSpeakerMaterialsClosesAt(e.target.value)}
                error={fieldErrors.speaker_materials_closes_at}
                hint="Mặc định tới khi sự kiện bắt đầu."
              />
              <TextInput
                id="ev-max-speakers"
                type="number"
                min={1}
                max={1000}
                label="Số diễn giả được duyệt tối đa"
                placeholder="Không giới hạn"
                value={maxSpeakers}
                onChange={(e) => setMaxSpeakers(e.target.value)}
                error={fieldErrors.max_speakers}
              />
            </div>
          ) : null}

          <div className="ui-flex ui-flex-wrap ui-justify-end ui-gap-2">
            <Button asChild variant="secondary">
              <Link to={backHref}>Hủy</Link>
            </Button>
            <Button type="submit" size="lg" loading={submitting}>
              {mode === "create" ? "Tạo bản nháp sự kiện" : "Lưu thay đổi"}
            </Button>
          </div>
        </form>
      </Card>
    </AdminPage>
  );
}

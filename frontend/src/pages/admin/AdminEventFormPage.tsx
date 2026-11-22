import { useEffect, useState, type FormEvent } from 'react';
import { Link, useNavigate, useParams } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { MarkdownEditorField } from '../../components/ui/MarkdownEditorField';
import { SelectField, TextInput, TextareaField } from '../../components/ui/FormFields';
import { EventBannerManager } from '../../components/admin/EventBannerManager';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { LoadingState } from '../../components/ui/Feedback';
import { apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { DEFAULT_DISPLAY_TIME_ZONE, toDatetimeLocalValue, toIsoUtcOrNull } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { countChars } from '../../lib/validation';
import { useI18n } from '../../i18n/I18nContext';
import type {
  AdminEventCapacityView,
  AdminEventView,
  EventMutationPayload,
  EventView,
  LocationType,
} from '../../types/api';

export function AdminEventFormPage({ mode }: { mode: 'create' | 'edit' }) {
  const { eventId } = useParams<{ eventId: string }>();
  const navigate = useNavigate();
  const { locale, t } = useI18n();

  const [originalEvent, setOriginalEvent] = useState<EventView | null>(null);
  const [originalVenueLimit, setOriginalVenueLimit] = useState<number | null>(null);
  const [activeExtraCapacity, setActiveExtraCapacity] = useState(0);
  const [generalRegisteredCount, setGeneralRegisteredCount] = useState(0);
  const [loading, setLoading] = useState(mode === 'edit');
  const [loadError, setLoadError] = useState<string | null>(null);

  useDocumentTitle(
    mode === 'create'
      ? t('routes.adminNewEvent')
      : originalEvent
        ? t('routes.adminEditEventPrefix', { title: originalEvent.title })
        : t('routes.adminEditEvent'),
  );

  const [title, setTitle] = useState('');
  const [description, setDescription] = useState('');
  const [startsAt, setStartsAt] = useState('');
  const [endsAt, setEndsAt] = useState('');
  const [timezone, setTimezone] = useState(DEFAULT_DISPLAY_TIME_ZONE);
  const [locationType, setLocationType] = useState<LocationType>('in_person');
  const [venueName, setVenueName] = useState('');
  const [venueAddress, setVenueAddress] = useState('');
  const [onlineUrl, setOnlineUrl] = useState('');
  const [capacity, setCapacity] = useState('100');
  const [venueCapacityLimit, setVenueCapacityLimit] = useState('');
  const [capacityChangeReason, setCapacityChangeReason] = useState('');
  const [registrationClosesAt, setRegistrationClosesAt] = useState('');
  const [cancellationDeadline, setCancellationDeadline] = useState('');

  const [speakerApplicationsEnabled, setSpeakerApplicationsEnabled] = useState(false);
  const [speakerAppClosesAt, setSpeakerAppClosesAt] = useState('');
  const [speakerMaterialsClosesAt, setSpeakerMaterialsClosesAt] = useState('');
  const [maxSpeakers, setMaxSpeakers] = useState('');

  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [nowMs, setNowMs] = useState(() => Date.now());

  useEffect(() => {
    if (mode !== 'edit' || !eventId) return;
    let active = true;
    const encodedId = encodeURIComponent(eventId);
    Promise.all([
      apiFetch<AdminEventView>(`/api/v1/events/${encodedId}`),
      apiFetch<AdminEventCapacityView>(`/api/v1/admin/events/${encodedId}/capacity`).catch(
        () => null,
      ),
    ])
      .then(([ev, capView]) => {
        if (!active) return;
        setNowMs(Date.now());
        setOriginalEvent(ev);
        setTitle(ev.title);
        setDescription(ev.description);
        setStartsAt(toDatetimeLocalValue(ev.starts_at, ev.timezone || DEFAULT_DISPLAY_TIME_ZONE));
        setEndsAt(toDatetimeLocalValue(ev.ends_at, ev.timezone || DEFAULT_DISPLAY_TIME_ZONE));
        setTimezone(ev.timezone || DEFAULT_DISPLAY_TIME_ZONE);
        setLocationType(ev.location.type);
        setVenueName(ev.location.venue_name ?? '');
        setVenueAddress(ev.location.venue_address ?? '');
        setOnlineUrl(ev.location.online_url ?? '');
        setCapacity(String(ev.capacity));
        setRegistrationClosesAt(
          toDatetimeLocalValue(ev.registration_closes_at, ev.timezone || DEFAULT_DISPLAY_TIME_ZONE),
        );
        setCancellationDeadline(
          toDatetimeLocalValue(ev.cancellation_deadline, ev.timezone || DEFAULT_DISPLAY_TIME_ZONE),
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
        setMaxSpeakers(ev.max_speakers !== null ? String(ev.max_speakers) : '');

        const hasValidCapView = Boolean(capView && typeof capView.base_capacity === 'number');
        const resolvedVenueLimit = hasValidCapView
          ? capView!.venue_capacity_limit
          : (ev.venue_capacity_limit ?? null);
        setOriginalVenueLimit(resolvedVenueLimit);
        setVenueCapacityLimit(resolvedVenueLimit !== null ? String(resolvedVenueLimit) : '');
        setActiveExtraCapacity(
          hasValidCapView
            ? (capView!.allocated_extra_count + capView!.consumed_extra_count)
            : ((ev.allocated_extra_count ?? 0) + (ev.extra_registered_count ?? 0)),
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
      [registrationClosesAt, setRegistrationClosesAt, originalEvent?.registration_closes_at],
      [cancellationDeadline, setCancellationDeadline, originalEvent?.cancellation_deadline],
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
      setFieldErrors({ timezone: t('admin.events.form.fixInvalidTimesBeforeTimezone') });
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
    mode === 'edit' &&
    originalEvent?.status === 'published' &&
    Boolean(originalEvent.starts_at) &&
    new Date(originalEvent.starts_at).getTime() <= nowCheckMs;
  const rescheduledToFuture = Boolean(
    parsedStartPreviewIso && new Date(parsedStartPreviewIso).getTime() > nowCheckMs,
  );
  const capacityLockedByStartedEvent = eventAlreadyStarted && !rescheduledToFuture;

  const trimmedVenueInput = venueCapacityLimit.trim();
  const draftVenueLimitNum =
    trimmedVenueInput === '' ? null : Number(trimmedVenueInput);
  const draftCapacityNum = Number(capacity);
  const hasCapacityOrVenueChange =
    mode === 'edit' &&
    Boolean(originalEvent) &&
    !capacityLockedByStartedEvent &&
    (draftCapacityNum !== originalEvent!.capacity || draftVenueLimitNum !== originalVenueLimit);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    const errs: Record<string, string> = {};

    const cleanTitle = title.trim();
    if (cleanTitle.length < 3 || cleanTitle.length > 200) {
      errs.title = t('admin.events.form.validation.titleRangeExact');
    }
    const cleanDesc = description.trim();
    const descLen = countChars(cleanDesc);
    if (descLen < 1 || descLen > 20000) {
      errs.description = t('admin.events.form.validation.descriptionRangeExact');
    }

    const startIso = toIsoUtcOrNull(startsAt, timezone, originalEvent?.starts_at);
    const endIso = toIsoUtcOrNull(endsAt, timezone, originalEvent?.ends_at);
    if (!startIso) {
      errs.starts_at = t('admin.events.form.validation.startsAtInvalidDst');
    }
    if (!endIso) {
      errs.ends_at = t('admin.events.form.validation.endsAtInvalidDst');
    }
    if (startIso && endIso && new Date(endIso) <= new Date(startIso)) {
      errs.ends_at = t('admin.events.form.validation.endsBeforeStarts');
    }

    const lockedOnSubmit =
      mode === 'edit' &&
      originalEvent?.status === 'published' &&
      Boolean(originalEvent.starts_at) &&
      new Date(originalEvent.starts_at).getTime() <= Date.now() &&
      !(startIso && new Date(startIso).getTime() > Date.now());

    const capNum = lockedOnSubmit && originalEvent ? originalEvent.capacity : Number(capacity);
    if (!Number.isInteger(capNum) || capNum < 1 || capNum > 100000) {
      errs.capacity = t('admin.events.form.validation.capacityRangeExact');
    } else if (mode === 'edit' && !lockedOnSubmit && capNum < generalRegisteredCount) {
      errs.capacity = t('admin.events.form.validation.capacityBelowGeneral', {
        count: generalRegisteredCount,
      });
    }

    let venueLimitNum: number | null = null;
    if (!lockedOnSubmit && venueCapacityLimit.trim() !== '') {
      const parsedLimit = Number(venueCapacityLimit.trim());
      if (!Number.isInteger(parsedLimit) || parsedLimit < 1 || parsedLimit > 100000) {
        errs.venue_capacity_limit = t('admin.events.form.validation.venueLimitRange');
      } else if (
        Number.isInteger(capNum) &&
        capNum + activeExtraCapacity > parsedLimit
      ) {
        errs.venue_capacity_limit = t('admin.events.form.validation.venueLimitBelowEffective', {
          limit: parsedLimit,
          effective: capNum + activeExtraCapacity,
        });
      } else {
        venueLimitNum = parsedLimit;
      }
    }

    const cleanReason = capacityChangeReason.trim();
    if (!lockedOnSubmit && cleanReason.length > 0 && countChars(cleanReason) > 500) {
      errs.capacity_change_reason = t('admin.events.form.validation.capacityReasonMax');
    }

    if ((locationType === 'in_person' || locationType === 'hybrid') && !venueName.trim()) {
      errs.venue_name = t('admin.events.form.validation.venueNameRequired');
    }
    if ((locationType === 'online' || locationType === 'hybrid') && !onlineUrl.trim()) {
      errs.online_url = t('admin.events.form.validation.onlineUrlRequired');
    }

    let maxSpeakersNum: number | null = null;
    if (maxSpeakers.trim() !== '') {
      const parsed = Number(maxSpeakers.trim());
      if (!Number.isInteger(parsed) || parsed < 1 || parsed > 1000) {
        errs.max_speakers = t('admin.events.form.validation.maxSpeakersRange');
      } else {
        maxSpeakersNum = parsed;
      }
    }

    for (const [key, value, original] of [
      ['registration_closes_at', registrationClosesAt, originalEvent?.registration_closes_at],
      ['cancellation_deadline', cancellationDeadline, originalEvent?.cancellation_deadline],
      ...(speakerApplicationsEnabled
        ? [
            [
              'speaker_application_closes_at',
              speakerAppClosesAt,
              originalEvent?.speaker_application_window.closes_at,
            ],
            [
              'speaker_materials_closes_at',
              speakerMaterialsClosesAt,
              originalEvent?.speaker_materials_closes_at,
            ],
          ]
        : []),
    ]) {
      if (value && !toIsoUtcOrNull(value, timezone, original)) {
        errs[key!] = t('admin.events.form.validation.invalidTimeForTimezone');
      }
    }

    setFieldErrors(errs);
    if (Object.keys(errs).length > 0 || !startIso || !endIso) return;

    const payload: EventMutationPayload = {
      title: cleanTitle,
      description: cleanDesc,
      starts_at: startIso,
      ends_at: endIso,
      timezone: timezone.trim() || DEFAULT_DISPLAY_TIME_ZONE,
      location: {
        type: locationType,
        venue_name: locationType === 'online' ? null : venueName.trim() || null,
        venue_address: locationType === 'online' ? null : venueAddress.trim() || null,
        online_url: locationType === 'in_person' ? null : onlineUrl.trim() || null,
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

    if (mode === 'create' && venueLimitNum !== null) {
      payload.venue_capacity_limit = venueLimitNum;
    } else if (mode === 'edit' && !lockedOnSubmit && originalEvent) {
      if (venueLimitNum !== originalVenueLimit) {
        payload.venue_capacity_limit = venueLimitNum;
      }
      if (
        (capNum !== originalEvent.capacity || venueLimitNum !== originalVenueLimit) &&
        cleanReason.length > 0
      ) {
        payload.capacity_change_reason = cleanReason;
      }
    }

    setSubmitting(true);
    try {
      const saved =
        mode === 'create'
          ? await apiFetch<AdminEventView>('/api/v1/admin/events', {
              method: 'POST',
              body: payload,
            })
          : await apiFetch<AdminEventView>(
              `/api/v1/admin/events/${encodeURIComponent(eventId!)}`,
              {
                method: 'PATCH',
                body: payload,
              },
            );
      navigate(`/admin/events/${saved.id}`);
    } catch (err) {
      setFieldErrors(extractFieldErrors(err, locale));
      setErrorMsg(getFriendlyErrorMessage(err, locale));
    } finally {
      setSubmitting(false);
    }
  };

  if (loading) {
    return <LoadingState label={t('admin.events.form.loading')} />;
  }

  if (loadError) {
    return <Alert tone="destructive">{loadError}</Alert>;
  }

  const backHref = mode === 'edit' && eventId ? `/admin/events/${eventId}` : '/admin/events';

  return (
    <div className="flex flex-col gap-5">
      <div>
        <Link to={backHref} className="text-sm text-subtle link-underline">
          {t('admin.events.form.backShort')}
        </Link>
        <h1 className="page-title mt-2">
          {mode === 'create'
            ? t('admin.events.form.createTitle')
            : t('admin.events.form.editTitle')}
        </h1>
      </div>

      {mode === 'edit' && originalEvent ? (
        <EventBannerManager event={originalEvent} onEventUpdated={setOriginalEvent} />
      ) : null}

      <Card>
        <form className="form-stack" onSubmit={handleSubmit} noValidate>
          {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

          <TextInput
            id="ev-title"
            label={t('admin.events.form.titleFieldLabel')}
            required
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            error={fieldErrors.title}
          />

          <MarkdownEditorField
            id="ev-description"
            label={t('admin.events.form.descriptionFieldLabel')}
            required
            maxLength={20000}
            rows={8}
            value={description}
            onChange={setDescription}
            error={fieldErrors.description}
          />

          <div className="grid-3">
            <TextInput
              id="ev-starts-at"
              type="datetime-local"
              step="any"
              label={t('admin.events.form.startsAtFieldLabel')}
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
              label={t('admin.events.form.endsAtFieldLabel')}
              required
              value={endsAt}
              onChange={(e) => setEndsAt(e.target.value)}
              error={fieldErrors.ends_at}
            />

            <SelectField
              id="ev-timezone"
              label={t('admin.events.form.timezoneLabel')}
              hint={t('admin.events.form.timezoneHint')}
              value={timezone}
              onChange={(e) => changeTimezone(e.target.value)}
              error={fieldErrors.timezone}
            >
              <option value="Asia/Ho_Chi_Minh">Asia/Ho_Chi_Minh (GMT+7)</option>
              {![
                'Asia/Ho_Chi_Minh',
                'UTC',
                'Asia/Tokyo',
                'Asia/Singapore',
                'America/Los_Angeles',
              ].includes(timezone) && <option value={timezone}>{timezone}</option>}
              <option value="UTC">UTC</option>
              <option value="Asia/Tokyo">Asia/Tokyo (GMT+9)</option>
              <option value="Asia/Singapore">Asia/Singapore (GMT+8)</option>
              <option value="America/Los_Angeles">America/Los_Angeles</option>
            </SelectField>
          </div>

          <hr className="divider" />

          <h2 className="section-title section-title-tight">
            {t('admin.events.form.venueCapacityHeading')}
          </h2>

          {capacityLockedByStartedEvent ? (
            <Alert tone="info">{t('admin.events.form.capacityLockedStartedAlert')}</Alert>
          ) : null}

          <div className="grid-3">
            <SelectField
              id="ev-location-type"
              label={t('admin.events.form.locationTypeLabel')}
              value={locationType}
              onChange={(e) => setLocationType(e.target.value as LocationType)}
            >
              <option value="in_person">{t('admin.events.form.locationTypes.in_person')}</option>
              <option value="online">{t('admin.events.form.locationTypes.online')}</option>
              <option value="hybrid">{t('admin.events.form.locationTypes.hybrid')}</option>
            </SelectField>

            <TextInput
              id="ev-capacity"
              type="number"
              min={1}
              max={100000}
              label={t('admin.events.form.capacityLabel')}
              required
              disabled={capacityLockedByStartedEvent}
              value={capacity}
              onChange={(e) => setCapacity(e.target.value)}
              error={fieldErrors.capacity}
              hint={t('admin.events.form.capacityGeneralHint')}
            />

            <TextInput
              id="ev-venue-limit"
              type="number"
              min={1}
              max={100000}
              label={t('admin.events.form.venueLimitLabel')}
              placeholder={t('admin.events.form.venueLimitPlaceholder')}
              disabled={capacityLockedByStartedEvent}
              value={venueCapacityLimit}
              onChange={(e) => setVenueCapacityLimit(e.target.value)}
              error={fieldErrors.venue_capacity_limit}
              hint={t('admin.events.form.venueLimitHint')}
            />
          </div>

          {hasCapacityOrVenueChange ? (
            <TextareaField
              id="ev-capacity-reason"
              label={t('admin.events.form.capacityReasonLabel')}
              rows={2}
              placeholder={t('admin.events.form.capacityReasonPlaceholder')}
              value={capacityChangeReason}
              onChange={(e) => setCapacityChangeReason(e.target.value)}
              error={fieldErrors.capacity_change_reason}
              hint={t('admin.events.form.capacityReasonHint')}
            />
          ) : null}

          {locationType !== 'online' ? (
            <div className="grid-2">
              <TextInput
                id="ev-venue-name"
                label={t('admin.events.form.venueNameLabel')}
                required
                value={venueName}
                onChange={(e) => setVenueName(e.target.value)}
                error={fieldErrors.venue_name}
              />
              <TextInput
                id="ev-venue-address"
                label={t('admin.events.form.venueAddressLabel')}
                value={venueAddress}
                onChange={(e) => setVenueAddress(e.target.value)}
                error={fieldErrors.venue_address}
              />
            </div>
          ) : null}

          {locationType !== 'in_person' ? (
            <TextInput
              id="ev-online-url"
              type="url"
              label={t('admin.events.form.onlineUrlLabel')}
              required
              placeholder="https://meet.example.com/room"
              value={onlineUrl}
              onChange={(e) => setOnlineUrl(e.target.value)}
              error={fieldErrors.online_url}
              hint={t('admin.events.form.onlineUrlHint')}
            />
          ) : null}

          <div className="grid-2">
            <TextInput
              id="ev-reg-close"
              type="datetime-local"
              step="any"
              label={t('admin.events.form.regClosesAtLabel')}
              value={registrationClosesAt}
              onChange={(e) => setRegistrationClosesAt(e.target.value)}
              error={fieldErrors.registration_closes_at}
            />
            <TextInput
              id="ev-cancel-close"
              type="datetime-local"
              step="any"
              label={t('admin.events.form.cancelDeadlineLabel')}
              value={cancellationDeadline}
              onChange={(e) => setCancellationDeadline(e.target.value)}
              error={fieldErrors.cancellation_deadline}
            />
          </div>

          <hr className="divider" />

          <h2 className="section-title section-title-tight">
            {t('admin.events.form.speakerConfigHeading')}
          </h2>

          <label className="checkbox-row">
            <input
              type="checkbox"
              checked={speakerApplicationsEnabled}
              onChange={(e) => setSpeakerApplicationsEnabled(e.target.checked)}
            />
            <span>{t('admin.events.form.speakerEnabledCheckbox')}</span>
          </label>

          {speakerApplicationsEnabled ? (
            <div className="grid-3">
              <TextInput
                id="ev-spk-close"
                type="datetime-local"
                step="any"
                label={t('admin.events.form.speakerAppClosesLabel')}
                value={speakerAppClosesAt}
                onChange={(e) => setSpeakerAppClosesAt(e.target.value)}
                error={fieldErrors.speaker_application_closes_at}
                hint={t('admin.events.form.speakerAppClosesHint')}
              />
              <TextInput
                id="ev-mat-close"
                type="datetime-local"
                step="any"
                label={t('admin.events.form.speakerMaterialsClosesLabel')}
                value={speakerMaterialsClosesAt}
                onChange={(e) => setSpeakerMaterialsClosesAt(e.target.value)}
                error={fieldErrors.speaker_materials_closes_at}
                hint={t('admin.events.form.speakerMaterialsClosesHint')}
              />
              <TextInput
                id="ev-max-speakers"
                type="number"
                min={1}
                max={1000}
                label={t('admin.events.form.maxSpeakersLabel')}
                placeholder={t('admin.events.form.maxSpeakersPlaceholder')}
                value={maxSpeakers}
                onChange={(e) => setMaxSpeakers(e.target.value)}
                error={fieldErrors.max_speakers}
              />
            </div>
          ) : null}

          <div className="flex items-center justify-end gap-2 mt-4">
            <Link to={backHref} className="btn btn-secondary">
              {t('admin.events.form.cancelBtn')}
            </Link>
            <Button type="submit" loading={submitting}>
              {mode === 'create'
                ? t('admin.events.form.createSubmitBtn')
                : t('admin.events.form.saveEditBtn')}
            </Button>
          </div>
        </form>
      </Card>
    </div>
  );
}

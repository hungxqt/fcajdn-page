import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Alert } from '../../components/ui/Alert';
import { ApplicantAttendanceBadge } from '../../components/admin/ApplicantAttendanceBadge';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { SelectField, TextInput, TextareaField } from '../../components/ui/FormFields';
import { Modal } from '../../components/ui/Modal';
import { Pagination } from '../../components/ui/Pagination';
import { useSafeAuthUser } from '../../components/admin/useSafeAuthUser';
import { ApiError, apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage, readErrorNumber } from '../../lib/errors';
import {
  computeEffectiveRegistrationStatus,
  formatEventDateTime,
  formatPendingAge,
  getExtraSlotPendingNotice,
  getPromotionNotice,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from '../../lib/format';
import { countChars } from '../../lib/validation';
import { hasMinSearchTermLength } from '../../lib/search';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { useI18n } from '../../i18n/I18nContext';
import type {
  AdminRegistrationView,
  GrantExtraSlotsResult,
  LifecycleFilter,
  ListResponse,
  PromoteNextResult,
  WaitlistItemView,
} from '../../types/api';

type Dialog =
  | { kind: 'override'; item: WaitlistItemView }
  | { kind: 'reject'; item: WaitlistItemView }
  | null;

interface OverCapacityPromptState {
  requestedCount: number;
  candidatePromoteCount: number;
  openGeneralReviewSlots: number;
  overCapacityCount: number;
  baseCapacity: number | null;
  generalRegisteredCount: number | null;
  eligibleGeneralPendingCount: number | null;
}

function normalizeLifecycle(raw: string | null): LifecycleFilter {
  if (raw === 'active' || raw === 'expired') return raw;
  return 'all';
}

/**
 * v1.7 / v1.10 Admin waiting list (API-66 list, API-67 promote, API-68 promote-next,
 * API-69 reject, API-86 single & multi-select targeted extra slots).
 * Promotion and targeted extra-slot allocation only move entries to "awaiting review";
 * attendance is NEVER confirmed until Admin approves via API-50.
 */
export function AdminWaitlistPage() {
  const { locale, t } = useI18n();
  useDocumentTitle(t('routes.adminWaitlist'));
  const user = useSafeAuthUser();
  const [searchParams, setSearchParams] = useSearchParams();
  const eventId = searchParams.get('event_id') || '';
  const lifecycle = normalizeLifecycle(searchParams.get('lifecycle'));
  const sourceType = searchParams.get('source_type') || '';
  const applicantStatus = searchParams.get('applicant_status') || '';
  const q = searchParams.get('q') || '';
  const sort = searchParams.get('sort') === '-waitlisted_at' ? '-waitlisted_at' : 'waitlisted_at';
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);

  const [result, setResult] = useState<ListResponse<WaitlistItemView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [success, setSuccess] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [dialog, setDialog] = useState<Dialog>(null);
  const [dialogText, setDialogText] = useState('');
  const [dialogError, setDialogError] = useState<string | null>(null);
  const [searchDraft, setSearchDraft] = useState(q);
  const [syncedQ, setSyncedQ] = useState(q);
  if (q !== syncedQ) {
    setSyncedQ(q);
    if (searchDraft.trim() !== q) {
      setSearchDraft(q);
    }
  }
  const [batchCount, setBatchCount] = useState('1');
  const [overCapacityPrompt, setOverCapacityPrompt] = useState<OverCapacityPromptState | null>(
    null,
  );

  // Targeted Extra Slots (API-86) selection & modal state
  const [selectedMap, setSelectedMap] = useState<Map<string, WaitlistItemView>>(() => new Map());
  const [grantTargets, setGrantTargets] = useState<WaitlistItemView[] | null>(null);
  const [grantReason, setGrantReason] = useState('');
  const [grantFifoReason, setGrantFifoReason] = useState('');
  const [forceFifoOverride, setForceFifoOverride] = useState(false);
  const [grantFieldErrors, setGrantFieldErrors] = useState<Record<string, string>>({});
  const [grantFormError, setGrantFormError] = useState<string | null>(null);
  const [grantSubmitting, setGrantSubmitting] = useState(false);

  const [nowMs, setNowMs] = useState(() => Date.now());
  const reqIdRef = useRef(0);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const trimmed = searchDraft.trim();
      if (trimmed !== q) {
        const next = new URLSearchParams(searchParams);
        if (hasMinSearchTermLength(trimmed)) {
          next.set('q', trimmed);
        } else if (trimmed.length === 0) {
          next.delete('q');
        } else {
          return;
        }
        next.delete('page');
        setSearchParams(next, { replace: true });
      }
    }, 300);
    return () => window.clearTimeout(timer);
  }, [searchDraft, q, searchParams, setSearchParams]);

  const load = useCallback(async () => {
    const reqId = ++reqIdRef.current;
    await Promise.resolve();
    if (reqId !== reqIdRef.current) return;
    setLoading(true);
    setLoadError(null);
    try {
      const res = await apiFetch<ListResponse<WaitlistItemView>>('/api/v1/admin/waitlist', {
        query: {
          ...(eventId ? { event_id: eventId } : {}),
          ...(lifecycle !== 'all' ? { lifecycle } : {}),
          ...(sourceType ? { source_type: sourceType } : {}),
          ...(applicantStatus ? { applicant_status: applicantStatus } : {}),
          ...(hasMinSearchTermLength(q) ? { q: q.trim() } : {}),
          sort,
          page,
          page_size: 20,
        },
      });
      if (reqId === reqIdRef.current) {
        setResult(res);
        setNowMs(Date.now());
        // Prune selected items that are no longer waitlisted or eligible
        setSelectedMap((prev) => {
          if (prev.size === 0) return prev;
          const byId = new Map(res.data.map((row) => [row.id, row]));
          const next = new Map<string, WaitlistItemView>();
          for (const [id, oldItem] of prev.entries()) {
            const refreshed = byId.get(id);
            if (refreshed) {
              if (refreshed.status === 'waitlisted' && refreshed.user.status === 'active') {
                next.set(id, refreshed);
              }
            } else if (!eventId || oldItem.event_id === eventId) {
              next.set(id, oldItem);
            }
          }
          return next;
        });
      }
    } catch (err) {
      if (reqId === reqIdRef.current) setLoadError(getFriendlyErrorMessage(err));
    } finally {
      if (reqId === reqIdRef.current) setLoading(false);
    }
  }, [eventId, lifecycle, sourceType, applicantStatus, q, sort, page]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void load();
    });
    return () => {
      active = false;
    };
  }, [load]);

  const setParam = (key: string, value: string) => {
    const next = new URLSearchParams(searchParams);
    if (value) next.set(key, value);
    else next.delete(key);
    if (key !== 'page') next.delete('page');
    if (key === 'event_id' || key === 'lifecycle') {
      setSelectedMap(new Map());
    }
    setSearchParams(next);
  };

  const isRowExpired = useCallback(
    (item: WaitlistItemView): boolean => {
      const effective = computeEffectiveRegistrationStatus(
        item.status,
        item.event_status,
        item.event_starts_at,
        item.effective_status,
        nowMs,
      );
      if (
        effective === 'waitlist_expired' ||
        effective === 'event_completed' ||
        effective === 'event_cancelled' ||
        item.event_status !== 'published'
      ) {
        return true;
      }
      const startsMs = new Date(item.event_starts_at).getTime();
      return Number.isFinite(startsMs) && startsMs <= nowMs;
    },
    [nowMs],
  );

  const isRowSelectableForExtraSlot = useCallback(
    (item: WaitlistItemView): boolean => {
      if (isRowExpired(item)) return false;
      if (user?.id === item.user.id) return false;
      if (item.user.status !== 'active') return false;
      return item.status === 'waitlisted';
    },
    [isRowExpired, user?.id],
  );

  const selectedItems = useMemo(() => Array.from(selectedMap.values()), [selectedMap]);
  const selectedEventId = selectedItems[0]?.event_id ?? null;

  const selectableCurrentPageRows = useMemo(() => {
    if (!result) return [];
    return result.data.filter(
      (item) =>
        isRowSelectableForExtraSlot(item) &&
        (!selectedEventId || item.event_id === selectedEventId),
    );
  }, [result, isRowSelectableForExtraSlot, selectedEventId]);

  const canSelectAllCurrentPage = useMemo(() => {
    if (selectableCurrentPageRows.length === 0) return false;
    const distinctEvents = new Set(selectableCurrentPageRows.map((r) => r.event_id));
    return distinctEvents.size === 1;
  }, [selectableCurrentPageRows]);

  const allSelectableChecked =
    canSelectAllCurrentPage &&
    selectableCurrentPageRows.every((row) => selectedMap.has(row.id));

  const toggleSelectRow = (item: WaitlistItemView) => {
    if (!isRowSelectableForExtraSlot(item)) return;
    setSelectedMap((prev) => {
      const next = new Map(prev);
      if (next.has(item.id)) {
        next.delete(item.id);
      } else {
        const currentFirst = next.values().next().value as WaitlistItemView | undefined;
        if (currentFirst && currentFirst.event_id !== item.event_id) {
          return prev;
        }
        next.set(item.id, item);
      }
      return next;
    });
  };

  const toggleSelectAllOnPage = () => {
    if (!canSelectAllCurrentPage) return;
    setSelectedMap((prev) => {
      const next = new Map(prev);
      if (allSelectableChecked) {
        for (const row of selectableCurrentPageRows) {
          next.delete(row.id);
        }
      } else {
        for (const row of selectableCurrentPageRows) {
          next.set(row.id, row);
        }
      }
      return next;
    });
  };

  const promote = async (item: WaitlistItemView, overrideReason?: string) => {
    setBusyId(item.id);
    setActionError(null);
    setSuccess(null);
    try {
      await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/waitlist/${encodeURIComponent(item.id)}/promote`,
        {
          method: 'POST',
          body: overrideReason
            ? { override_fifo: true, override_reason: overrideReason }
            : {},
        },
      );
      setDialog(null);
      setSuccess(t('admin.waitlist.messages.promotedSingle', { name: item.user.name }));
      await load();
    } catch (err) {
      if (dialog) {
        const fields = extractFieldErrors(err, locale);
        setDialogError(fields.override_reason ?? getFriendlyErrorMessage(err, locale));
      } else {
        setActionError(getFriendlyErrorMessage(err, locale));
        if (err instanceof ApiError && err.status === 409) await load();
      }
    } finally {
      setBusyId(null);
    }
  };

  const reject = async (item: WaitlistItemView, note: string) => {
    setBusyId(item.id);
    setDialogError(null);
    try {
      await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/waitlist/${encodeURIComponent(item.id)}/reject`,
        { method: 'POST', body: { review_note: note } },
      );
      setDialog(null);
      setSuccess(t('admin.waitlist.messages.rejectedSingle', { name: item.user.name }));
      await load();
    } catch (err) {
      const fields = extractFieldErrors(err, locale);
      setDialogError(fields.review_note ?? getFriendlyErrorMessage(err, locale));
    } finally {
      setBusyId(null);
    }
  };

  const executePromoteNext = async (count: number, confirmOverCapacity: boolean) => {
    if (!eventId) return;
    setBusyId('batch');
    setActionError(null);
    setSuccess(null);
    try {
      const res = await apiFetch<PromoteNextResult>(
        `/api/v1/admin/events/${encodeURIComponent(eventId)}/waitlist/promote-next`,
        {
          method: 'POST',
          body: confirmOverCapacity
            ? { count, confirm_over_capacity: true }
            : { count },
        },
      );
      setOverCapacityPrompt(null);
      setSuccess(
        t('admin.waitlist.messages.promotedBatch', {
          promoted: res.promoted_count,
          remaining: res.remaining_eligible_waitlist_count,
        }),
      );
      await load();
    } catch (err) {
      if (
        err instanceof ApiError &&
        err.status === 409 &&
        err.code === 'over_capacity_confirmation_required' &&
        !confirmOverCapacity
      ) {
        const cand = readErrorNumber(err.errors, 'candidate_promote_count') ?? count;
        const openSlots = readErrorNumber(err.errors, 'open_general_review_slots') ?? 0;
        const over =
          readErrorNumber(err.errors, 'over_capacity_count') ?? Math.max(1, cand - openSlots);
        setOverCapacityPrompt({
          requestedCount: count,
          candidatePromoteCount: cand,
          openGeneralReviewSlots: openSlots,
          overCapacityCount: over,
          baseCapacity: readErrorNumber(err.errors, 'base_capacity'),
          generalRegisteredCount: readErrorNumber(err.errors, 'general_registered_count'),
          eligibleGeneralPendingCount: readErrorNumber(err.errors, 'eligible_general_pending_count'),
        });
        return;
      }
      // promote-next is not idempotent: never auto-retry, reload the queue instead.
      setOverCapacityPrompt(null);
      setActionError(getFriendlyErrorMessage(err, locale));
      await load();
    } finally {
      setBusyId(null);
    }
  };

  const promoteNext = async (e: FormEvent) => {
    e.preventDefault();
    if (!eventId) return;
    const count = Number(batchCount);
    if (!Number.isInteger(count) || count < 1 || count > 50) {
      setActionError(t('admin.waitlist.messages.batchCountError'));
      return;
    }
    await executePromoteNext(count, false);
  };

  const openGrantModal = (targets: WaitlistItemView[]) => {
    if (targets.length === 0) return;
    setGrantTargets(targets);
    setGrantReason('');
    setGrantFifoReason('');
    setForceFifoOverride(false);
    setGrantFieldErrors({});
    setGrantFormError(null);
  };

  const batchNeedsFifoOverride = useMemo(() => {
    if (!grantTargets || grantTargets.length === 0) return false;
    if (forceFifoOverride) return true;
    const positions = grantTargets
      .map((item) => item.fifo_position)
      .filter((p): p is number => typeof p === 'number' && p >= 1);
    if (positions.length !== grantTargets.length) {
      // Unknown FIFO position on a waitlisted row — require override if can_promote_fifo is false on single row
      return grantTargets.some((item) => !item.can_promote_fifo);
    }
    const maxPos = Math.max(...positions);
    return maxPos > positions.length;
  }, [grantTargets, forceFifoOverride]);

  const handleGrantSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!grantTargets || grantTargets.length === 0) return;
    setGrantFieldErrors({});
    setGrantFormError(null);

    const errs: Record<string, string> = {};
    const cleanGrantReason = grantReason.trim();
    const grantLen = countChars(cleanGrantReason);
    if (grantLen < 1 || grantLen > 500) {
      errs.grant_reason = t('admin.waitlist.messages.grantReasonRequired');
    }

    const cleanFifoReason = grantFifoReason.trim();
    if (batchNeedsFifoOverride) {
      const fifoLen = countChars(cleanFifoReason);
      if (fifoLen < 1 || fifoLen > 500) {
        errs.fifo_override_reason = t('admin.waitlist.messages.fifoOverrideReasonRequired');
      }
    }

    if (Object.keys(errs).length > 0) {
      setGrantFieldErrors(errs);
      return;
    }

    const targetEventId = grantTargets[0].event_id;
    const registrationIds = grantTargets.map((item) => item.id);

    setGrantSubmitting(true);
    try {
      const res = await apiFetch<GrantExtraSlotsResult>(
        `/api/v1/admin/events/${encodeURIComponent(targetEventId)}/extra-slots`,
        {
          method: 'POST',
          body: {
            registration_ids: registrationIds,
            grant_reason: cleanGrantReason,
            ...(batchNeedsFifoOverride
              ? {
                  override_fifo: true,
                  fifo_override_reason: cleanFifoReason,
                }
              : {}),
          },
        },
      );
      setGrantTargets(null);
      setSelectedMap((prev) => {
        const next = new Map(prev);
        for (const id of registrationIds) {
          next.delete(id);
        }
        return next;
      });
      setSuccess(t('admin.waitlist.messages.grantSuccess', { count: res.granted_count }));
      await load();
    } catch (err) {
      if (err instanceof ApiError && err.code === 'waitlist_fifo_violation') {
        setForceFifoOverride(true);
        setGrantFormError(t('admin.waitlist.messages.fifoViolationBanner'));
        return;
      }
      const fields = extractFieldErrors(err, locale);
      setGrantFieldErrors(fields);
      setGrantFormError(getFriendlyErrorMessage(err, locale));
      if (err instanceof ApiError && err.status === 409) {
        void load();
      }
    } finally {
      setGrantSubmitting(false);
    }
  };

  const openDialog = (next: Dialog) => {
    setDialog(next);
    setDialogText('');
    setDialogError(null);
  };

  const submitDialog = async (e: FormEvent) => {
    e.preventDefault();
    if (!dialog) return;
    const text = dialogText.trim();
    if (dialog.kind === 'override') {
      if (text.length < 1 || text.length > 500) {
        setDialogError(t('admin.waitlist.messages.overrideReasonRequired'));
        return;
      }
      await promote(dialog.item, text);
    } else {
      if (text.length < 1 || text.length > 1000) {
        setDialogError(t('admin.waitlist.messages.rejectReasonRequired'));
        return;
      }
      await reject(dialog.item, text);
    }
  };

  const filteredEventSample = eventId
    ? result?.data.find((item) => item.event_id === eventId)
    : undefined;
  const filteredEventExpired = filteredEventSample ? isRowExpired(filteredEventSample) : false;
  const filteredEventLockedExplain = filteredEventSample
    ? filteredEventSample.event_status === 'completed'
      ? t('admin.waitlist.eventBar.lockedCompleted')
      : filteredEventSample.event_status === 'cancelled'
        ? t('admin.waitlist.eventBar.lockedCancelled')
        : filteredEventExpired
          ? t('admin.waitlist.eventBar.lockedExpired')
          : null
    : null;

  return (
    <div className="flex flex-col gap-5">
      <div>
        <h1 className="page-title">{t('admin.waitlist.headingExact')}</h1>
        <p className="page-subtitle">
          {t('admin.waitlist.subtitlePrefix')} {getPromotionNotice(locale)}
        </p>
      </div>

      <Card>
        <form
          className="grid-3"
          onSubmit={(e) => {
            e.preventDefault();
            setParam('q', searchDraft.trim());
          }}
        >
          <TextInput
            id="waitlist-event"
            label={t('admin.waitlist.filters.eventIdExactLabel')}
            value={eventId}
            onChange={(e) => setParam('event_id', e.target.value.trim())}
            placeholder={t('admin.waitlist.filters.eventIdExactPlaceholder')}
          />
          <SelectField
            id="waitlist-lifecycle"
            label={t('admin.waitlist.filters.lifecycleExactLabel')}
            value={lifecycle}
            onChange={(e) =>
              setParam('lifecycle', e.target.value === 'all' ? '' : e.target.value)
            }
          >
            <option value="all">{t('admin.waitlist.filters.optAll')}</option>
            <option value="active">{t('admin.waitlist.filters.optActive')}</option>
            <option value="expired">{t('admin.waitlist.filters.optExpired')}</option>
          </SelectField>
          <SelectField
            id="waitlist-source"
            label={t('admin.waitlist.filters.sourceLabel')}
            value={sourceType}
            onChange={(e) => setParam('source_type', e.target.value)}
          >
            <option value="">{t('admin.waitlist.filters.optAll')}</option>
            <option value="direct">{t('admin.waitlist.filters.srcDirect')}</option>
            <option value="speaker_fallback">{t('admin.waitlist.filters.srcFallback')}</option>
          </SelectField>
          <SelectField
            id="waitlist-applicant-status"
            label={t('admin.waitlist.filters.applicantExactLabel')}
            value={applicantStatus}
            onChange={(e) => setParam('applicant_status', e.target.value)}
          >
            <option value="">{t('admin.waitlist.filters.optAll')}</option>
            <option value="active">{t('admin.waitlist.filters.accActive')}</option>
            <option value="suspended">{t('admin.waitlist.filters.accSuspended')}</option>
            <option value="deactivated">{t('admin.waitlist.filters.accDeactivated')}</option>
          </SelectField>
          <TextInput
            id="waitlist-q"
            label={t('admin.waitlist.filters.searchLabel')}
            type="search"
            autoCorrect="off"
            autoCapitalize="none"
            spellCheck={false}
            placeholder={t('admin.waitlist.filters.searchPlaceholder')}
            value={searchDraft}
            maxLength={100}
            onChange={(e) => setSearchDraft(e.target.value)}
          />
          <SelectField
            id="waitlist-sort"
            label={t('admin.waitlist.filters.sortLabel')}
            value={sort}
            onChange={(e) => setParam('sort', e.target.value)}
          >
            <option value="waitlisted_at">{t('admin.waitlist.filters.sortOldest')}</option>
            <option value="-waitlisted_at">{t('admin.waitlist.filters.sortNewest')}</option>
          </SelectField>
          <div className="flex items-end">
            <Button type="submit" variant="secondary">
              {t('admin.waitlist.filters.filterBtn')}
            </Button>
          </div>
        </form>

        {eventId ? (
          <div className="mt-4 flex flex-col gap-2">
            {filteredEventSample ? (
              <div className="text-xs text-muted pill-balance-row tabular-nums">
                <span>
                  {t('admin.waitlist.eventBar.eventLabel')}{' '}
                  <strong>{filteredEventSample.event_title}</strong>
                </span>
                <span>
                  {t('admin.waitlist.eventBar.seatsLine', {
                    registered: filteredEventSample.event_registered_count,
                    capacity: filteredEventSample.event_capacity,
                    remaining: filteredEventSample.seats_remaining,
                  })}
                </span>
                {filteredEventSample.open_general_review_slots !== undefined ? (
                  <span>
                    {t('admin.waitlist.eventBar.openSlotsLine')}{' '}
                    <strong>{filteredEventSample.open_general_review_slots}</strong>
                  </span>
                ) : null}
                {(filteredEventSample.allocated_extra_count ?? 0) > 0 ? (
                  <Badge tone="outline">
                    {t('admin.waitlist.eventBar.extraOpenBadge', {
                      count: filteredEventSample.allocated_extra_count ?? 0,
                    })}
                  </Badge>
                ) : null}
                {!filteredEventExpired && (filteredEventSample.stalled_pending_count ?? 0) > 0 ? (
                  <Badge tone="destructive">
                    {t('admin.waitlist.eventBar.stalledBadge', {
                      count: filteredEventSample.stalled_pending_count ?? 0,
                    })}
                  </Badge>
                ) : null}
              </div>
            ) : null}
            <form className="flex items-end gap-2 flex-wrap" onSubmit={promoteNext}>
              <TextInput
                id="waitlist-batch-count"
                label={t('admin.waitlist.eventBar.batchCountLabel')}
                type="number"
                min={1}
                max={50}
                disabled={filteredEventExpired}
                value={batchCount}
                onChange={(e) => setBatchCount(e.target.value)}
              />
              <Button
                type="submit"
                loading={busyId === 'batch'}
                disabled={busyId !== null || filteredEventExpired}
              >
                {t('admin.waitlist.eventBar.promoteNextBtn')}
              </Button>
            </form>
            {filteredEventLockedExplain ? (
              <p className="text-xs text-subtle m-0">{filteredEventLockedExplain}</p>
            ) : null}
          </div>
        ) : (
          <p className="text-xs text-subtle mt-3 mb-0">
            {t('admin.waitlist.eventBar.selectEventHint')}
          </p>
        )}
      </Card>

      {selectedItems.length > 0 ? (
        <div
          className="batch-selection-bar"
          role="region"
          aria-label={t('admin.waitlist.batchBar.ariaRegion')}
        >
          <div className="text-sm">
            {t('admin.waitlist.batchBar.selectedPrefix')} <strong>{selectedItems.length}</strong>{' '}
            {t('admin.waitlist.batchBar.selectedMiddle')}{' '}
            <strong>{selectedItems[0].event_title}</strong>
          </div>
          <div className="flex items-center gap-2 flex-wrap">
            <Button
              size="sm"
              variant="secondary"
              onClick={() => setSelectedMap(new Map())}
              disabled={grantSubmitting}
            >
              {t('admin.waitlist.batchBar.clearBtn')}
            </Button>
            <Button
              size="sm"
              onClick={() => openGrantModal(selectedItems)}
              disabled={busyId !== null || grantSubmitting}
            >
              {t('admin.waitlist.batchBar.grantExtraBtn', { count: selectedItems.length })}
            </Button>
          </div>
        </div>
      ) : null}

      <div role="status" aria-live="polite">
        {success ? <Alert tone="success">{success}</Alert> : null}
      </div>
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {loadError ? (
        <Alert tone="destructive">
          {loadError}{' '}
          <Button variant="secondary" size="sm" onClick={() => void load()}>
            {t('common.retry')}
          </Button>
        </Alert>
      ) : null}

      {loading && !result ? (
        <LoadingState label={t('admin.waitlist.loading')} />
      ) : result && result.data.length === 0 ? (
        <EmptyState
          title={t('admin.waitlist.emptyTitle')}
          description={t('admin.waitlist.emptyDesc')}
        />
      ) : result ? (
        <div className="flex flex-col gap-3" aria-busy={loading}>
          {canSelectAllCurrentPage ? (
            <div className="flex items-center gap-2 text-xs text-muted">
              <label className="checkbox-row">
                <input
                  type="checkbox"
                  checked={allSelectableChecked}
                  onChange={toggleSelectAllOnPage}
                />
                <span>
                  {t('admin.waitlist.selectAllValid', {
                    count: selectableCurrentPageRows.length,
                  })}
                </span>
              </label>
            </div>
          ) : null}

          {result.data.map((item) => {
            const own = user?.id === item.user.id;
            const effectiveStatus = computeEffectiveRegistrationStatus(
              item.status,
              item.event_status,
              item.event_starts_at,
              item.effective_status,
              nowMs,
            );
            const expired = isRowExpired(item);
            const checked = selectedMap.has(item.id);
            const differentSelectedEvent =
              Boolean(selectedEventId) && selectedEventId !== item.event_id;
            const canSelectRow =
              isRowSelectableForExtraSlot(item) && (!differentSelectedEvent || checked);
            const canGrantSingle = isRowSelectableForExtraSlot(item) && busyId === null;
            const waitAgeSeconds = !expired
              ? Math.max(0, Math.floor((nowMs - new Date(item.waitlisted_at).getTime()) / 1000))
              : null;
            const waitAgeLabel = formatPendingAge(waitAgeSeconds, locale);
            const stalledCount = expired ? 0 : (item.stalled_pending_count ?? 0);

            const expiredRowExplanation =
              effectiveStatus === 'event_completed'
                ? t('admin.waitlist.row.rowExpiredCompleted')
                : effectiveStatus === 'event_cancelled'
                  ? t('admin.waitlist.row.rowExpiredCancelled')
                  : expired
                    ? t('admin.waitlist.row.rowExpiredStarted')
                    : null;

            return (
              <Card key={item.id} compact>
                <div className="flex items-start justify-between gap-4 flex-wrap">
                  <div className="flex items-start gap-3 participation-item-main">
                    <input
                      type="checkbox"
                      className="row-checkbox mt-1"
                      aria-label={t('admin.waitlist.row.selectRowAria', { name: item.user.name })}
                      checked={checked}
                      disabled={!canSelectRow}
                      title={
                        differentSelectedEvent
                          ? t('admin.waitlist.row.differentEventTitle')
                          : expiredRowExplanation ?? undefined
                      }
                      onChange={() => toggleSelectRow(item)}
                    />
                    <div className="min-w-0 flex-1">
                      <div className="pill-balance-row">
                        <Badge tone={registrationStatusBadgeTone(effectiveStatus)}>
                          {registrationStatusLabel(effectiveStatus, item.status, locale)}
                        </Badge>
                        {item.fifo_position && !expired ? (
                          <Badge tone="outline">
                            {t('admin.waitlist.row.fifoPosShort', { pos: item.fifo_position })}
                          </Badge>
                        ) : null}
                        <Badge tone="outline">
                          {item.source_type === 'speaker_fallback'
                            ? t('admin.waitlist.filters.srcFallback')
                            : t('admin.waitlist.filters.srcDirect')}
                        </Badge>
                        {!expired && item.is_eligible_for_auto_promote ? (
                          <Badge tone="neutral">{t('admin.waitlist.row.eligibleAutoPromote')}</Badge>
                        ) : null}
                        {item.user.status !== 'active' ? (
                          <Badge tone="destructive">
                            {item.user.status === 'deactivated'
                              ? t('admin.waitlist.row.accountClosedBadge')
                              : t('admin.waitlist.row.accountSuspendedBadge')}
                          </Badge>
                        ) : null}
                        {stalledCount > 0 ? (
                          <Badge tone="destructive">
                            {t('admin.waitlist.row.stalledRowBadge', { count: stalledCount })}
                          </Badge>
                        ) : null}
                      </div>
                      <div className="mt-2 font-semibold">
                        {item.user.name} ·{' '}
                        <span className="text-sm text-muted">{item.user.email}</span>
                      </div>
                      <div className="mt-1">
                        <ApplicantAttendanceBadge
                          applicantId={item.user.id}
                          attendance={item.applicant_attendance}
                        />
                      </div>
                      <div className="text-sm text-muted mt-1 tabular-nums">
                        <Link to={`/admin/events/${item.event_id}`} className="link-underline">
                          {item.event_title}
                        </Link>
                        {t('admin.waitlist.row.seatsStats', {
                          time: formatEventDateTime(item.event_starts_at, locale),
                          remaining: item.seats_remaining,
                          capacity: item.event_capacity,
                          pending: item.active_pending_count,
                        })}
                        {item.open_general_review_slots !== undefined
                          ? t('admin.waitlist.row.openSlotsSuffix', {
                              count: item.open_general_review_slots,
                            })
                          : ''}
                        {(item.allocated_extra_count ?? 0) > 0
                          ? t('admin.waitlist.row.extraOpenSuffix', {
                              count: item.allocated_extra_count ?? 0,
                            })
                          : ''}
                      </div>
                      <div className="text-xs text-subtle mt-1 tabular-nums">
                        {t('admin.waitlist.row.joinedAt', {
                          time: formatEventDateTime(item.waitlisted_at, locale),
                        })}
                        {waitAgeLabel
                          ? t('admin.waitlist.row.waitedAge', { age: waitAgeLabel })
                          : ''}
                      </div>
                      <div className="mt-2 text-xs pre-line">
                        <strong>{t('admin.waitlist.row.reasonLabel')}</strong> {item.reason}
                      </div>
                      {expiredRowExplanation ? (
                        <div className="mt-2 text-xs text-subtle">{expiredRowExplanation}</div>
                      ) : null}
                    </div>
                  </div>
                  <div className="flex flex-col items-end gap-2">
                    {own ? (
                      <span className="text-xs text-subtle">{t('admin.waitlist.row.ownNote')}</span>
                    ) : null}
                    <div className="flex items-center gap-2 flex-wrap">
                      <Button
                        size="sm"
                        onClick={() => void promote(item)}
                        disabled={!item.can_promote_fifo || expired || own || busyId !== null}
                        loading={busyId === item.id && !dialog}
                      >
                        {t('admin.waitlist.row.promoteFifoBtn')}
                      </Button>
                      {item.can_promote_with_override &&
                      !item.can_promote_fifo &&
                      !expired &&
                      !own ? (
                        <Button
                          size="sm"
                          variant="outline"
                          disabled={busyId !== null}
                          onClick={() => openDialog({ kind: 'override', item })}
                        >
                          {t('admin.waitlist.row.overrideBtn')}
                        </Button>
                      ) : null}
                      <Button
                        size="sm"
                        variant="secondary"
                        disabled={!canGrantSingle}
                        onClick={() => openGrantModal([item])}
                      >
                        {t('admin.waitlist.row.grantExtraBtn')}
                      </Button>
                      <Button
                        size="sm"
                        variant="destructive-outline"
                        disabled={own || item.event_status !== 'published' || busyId !== null}
                        onClick={() => openDialog({ kind: 'reject', item })}
                      >
                        {t('admin.waitlist.row.rejectBtn')}
                      </Button>
                    </div>
                  </div>
                </div>
              </Card>
            );
          })}
          <Pagination meta={result.meta} onPageChange={(p) => setParam('page', String(p))} />
        </div>
      ) : null}

      <Modal
        open={dialog !== null}
        title={
          dialog?.kind === 'override'
            ? t('admin.waitlist.modals.overrideTitle')
            : t('admin.waitlist.modals.rejectTitle')
        }
        onClose={() => busyId === null && setDialog(null)}
        footer={
          <>
            <Button variant="secondary" onClick={() => setDialog(null)} disabled={busyId !== null}>
              {t('common.cancel')}
            </Button>
            <Button
              type="submit"
              form="waitlist-dialog-form"
              variant={dialog?.kind === 'reject' ? 'destructive' : 'primary'}
              loading={busyId !== null}
            >
              {dialog?.kind === 'override'
                ? t('admin.waitlist.modals.confirmOverrideBtn')
                : t('admin.waitlist.modals.confirmRejectBtn')}
            </Button>
          </>
        }
      >
        <form id="waitlist-dialog-form" className="form-stack" onSubmit={submitDialog} noValidate>
          {dialog?.kind === 'override' ? (
            <Alert tone="warning">
              {t('admin.waitlist.modals.overrideAlert')} {getPromotionNotice(locale)}
            </Alert>
          ) : null}
          <TextareaField
            id="waitlist-dialog-text"
            label={
              dialog?.kind === 'override'
                ? t('admin.waitlist.modals.overrideFieldLabel')
                : t('admin.waitlist.modals.rejectFieldLabel')
            }
            required
            rows={3}
            value={dialogText}
            onChange={(e) => {
              setDialogText(e.target.value);
              if (dialogError) setDialogError(null);
            }}
            error={dialogError ?? undefined}
            hint={
              dialog?.kind === 'override'
                ? t('admin.waitlist.modals.hint500')
                : t('admin.waitlist.modals.hint1000')
            }
          />
        </form>
      </Modal>

      <Modal
        open={overCapacityPrompt !== null}
        title={t('admin.waitlist.modals.overCapacityTitle')}
        onClose={() => busyId === null && setOverCapacityPrompt(null)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setOverCapacityPrompt(null)}
              disabled={busyId !== null}
            >
              {t('common.cancel')}
            </Button>
            <Button
              loading={busyId === 'batch'}
              onClick={() =>
                overCapacityPrompt &&
                void executePromoteNext(overCapacityPrompt.requestedCount, true)
              }
            >
              {t('admin.waitlist.modals.overCapacityConfirmBtn')}
            </Button>
          </>
        }
      >
        {overCapacityPrompt ? (
          <div className="form-stack">
            <Alert tone="warning">
              {t('admin.waitlist.modals.overCapacityBefore')}{' '}
              <strong>{overCapacityPrompt.candidatePromoteCount}</strong>{' '}
              {t('admin.waitlist.modals.overCapacityMid')}{' '}
              <strong>{overCapacityPrompt.openGeneralReviewSlots}</strong>{' '}
              {t('admin.waitlist.modals.overCapacityAfter', {
                over: overCapacityPrompt.overCapacityCount,
              })}
            </Alert>
            <p className="text-sm text-muted m-0">
              {overCapacityPrompt.baseCapacity !== null &&
              overCapacityPrompt.generalRegisteredCount !== null ? (
                <>
                  {t('admin.waitlist.modals.overCapacityBaseLine', {
                    registered: overCapacityPrompt.generalRegisteredCount,
                    base: overCapacityPrompt.baseCapacity,
                  })}
                  {overCapacityPrompt.eligibleGeneralPendingCount !== null
                    ? t('admin.waitlist.modals.overCapacityPendingSuffix', {
                        count: overCapacityPrompt.eligibleGeneralPendingCount,
                      })
                    : ''}
                  .{' '}
                </>
              ) : null}
              {getPromotionNotice(locale)}
            </p>
          </div>
        ) : null}
      </Modal>

      <Modal
        open={grantTargets !== null}
        title={
          grantTargets && grantTargets.length > 1
            ? t('admin.waitlist.modals.grantTitleMany', { count: grantTargets.length })
            : t('admin.waitlist.modals.grantTitleOne')
        }
        onClose={() => !grantSubmitting && setGrantTargets(null)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setGrantTargets(null)}
              disabled={grantSubmitting}
            >
              {t('common.cancel')}
            </Button>
            <Button
              type="submit"
              form="grant-extra-slots-form"
              loading={grantSubmitting}
            >
              {t('admin.waitlist.modals.grantConfirmBtn')}
            </Button>
          </>
        }
      >
        <form
          id="grant-extra-slots-form"
          className="form-stack"
          onSubmit={handleGrantSubmit}
          noValidate
        >
          {grantFormError ? <Alert tone="destructive">{grantFormError}</Alert> : null}
          <Alert tone="info">{getExtraSlotPendingNotice(locale)}</Alert>

          {grantTargets ? (
            <div className="text-xs text-muted">
              <strong>
                {t('admin.waitlist.modals.grantSelectedLabel', { count: grantTargets.length })}
              </strong>{' '}
              {grantTargets
                .map((row) =>
                  row.fifo_position ? `${row.user.name} (#${row.fifo_position})` : row.user.name,
                )
                .join(', ')}
            </div>
          ) : null}

          <TextareaField
            id="grant-extra-reason"
            label={t('admin.waitlist.modals.grantReasonLabel')}
            required
            rows={3}
            placeholder={t('admin.waitlist.modals.grantReasonPlaceholder')}
            value={grantReason}
            onChange={(e) => {
              setGrantReason(e.target.value);
              if (grantFieldErrors.grant_reason) {
                setGrantFieldErrors((prev) => ({ ...prev, grant_reason: '' }));
              }
            }}
            error={grantFieldErrors.grant_reason || undefined}
            hint={t('admin.waitlist.modals.grantReasonHint')}
          />

          {batchNeedsFifoOverride ? (
            <>
              <Alert tone="warning">{t('admin.waitlist.modals.fifoWarningAlert')}</Alert>
              <TextareaField
                id="grant-fifo-override-reason"
                label={t('admin.waitlist.modals.fifoReasonLabel')}
                required
                rows={3}
                placeholder={t('admin.waitlist.modals.fifoReasonPlaceholder')}
                value={grantFifoReason}
                onChange={(e) => {
                  setGrantFifoReason(e.target.value);
                  if (grantFieldErrors.fifo_override_reason) {
                    setGrantFieldErrors((prev) => ({ ...prev, fifo_override_reason: '' }));
                  }
                }}
                error={grantFieldErrors.fifo_override_reason || undefined}
                hint={t('admin.waitlist.modals.fifoReasonHint')}
              />
            </>
          ) : null}
        </form>
      </Modal>
    </div>
  );
}

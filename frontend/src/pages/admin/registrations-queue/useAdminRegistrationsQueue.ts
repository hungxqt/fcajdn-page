import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { useSearchParams } from 'react-router-dom';
import { useSafeAuthUser } from '../../../components/admin/useSafeAuthUser';
import { ApiError, apiFetch } from '../../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage, readErrorNumber } from '../../../lib/errors';
import { countChars, validateReviewNote } from '../../../lib/validation';
import { hasMinSearchTermLength } from '../../../lib/search';
import type {
  AdminRegistrationSort,
  AdminRegistrationView,
  GrantExtraSlotsResult,
  LifecycleFilter,
  ListResponse,
  QueueCategoryFilter,
  RegistrationStatus,
} from '../../../types/api';

const VALID_STATUSES: RegistrationStatus[] = [
  'waitlisted',
  'pending',
  'registered',
  'rejected',
  'cancelled',
];

const VALID_SORTS: AdminRegistrationSort[] = [
  'priority',
  'applied_at',
  '-applied_at',
  'pending_since',
  '-pending_since',
];

function normalizeStatusParam(raw: string | null): RegistrationStatus {
  if (raw && VALID_STATUSES.includes(raw as RegistrationStatus)) {
    return raw as RegistrationStatus;
  }
  return 'pending';
}

function normalizeLifecycleParam(raw: string | null): LifecycleFilter {
  if (raw === 'active' || raw === 'expired') return raw;
  return 'all';
}

function normalizeQueueCategoryParam(raw: string | null): QueueCategoryFilter {
  if (raw === 'direct_pending' || raw === 'promoted_waitlist' || raw === 'targeted_extra') {
    return raw;
  }
  return 'all';
}

function normalizeSortParam(
  raw: string | null,
  status: RegistrationStatus,
): AdminRegistrationSort {
  if (raw && VALID_SORTS.includes(raw as AdminRegistrationSort)) {
    return raw as AdminRegistrationSort;
  }
  return status === 'pending' ? 'priority' : 'applied_at';
}

interface PriorityOverrideModalState {
  item: AdminRegistrationView;
  priorityRank: number | null;
  aheadCount: number | null;
}

export function useAdminRegistrationsQueue() {
  const user = useSafeAuthUser();
  const [searchParams, setSearchParams] = useSearchParams();
  const eventIdParam = searchParams.get('event_id') || '';
  const status = normalizeStatusParam(searchParams.get('status'));
  const lifecycle = normalizeLifecycleParam(searchParams.get('lifecycle'));
  const queueCategory = normalizeQueueCategoryParam(searchParams.get('queue_category'));
  const stalledOnly = searchParams.get('stalled') === 'true';
  const qParam = searchParams.get('q') || '';
  const sort = normalizeSortParam(searchParams.get('sort'), status);
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);

  const [searchInput, setSearchInput] = useState(qParam);
  const [syncedQParam, setSyncedQParam] = useState(qParam);
  if (qParam !== syncedQParam) {
    setSyncedQParam(qParam);
    if (searchInput.trim() !== qParam) {
      setSearchInput(qParam);
    }
  }
  const [result, setResult] = useState<ListResponse<AdminRegistrationView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [approvingId, setApprovingId] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);

  // Priority Override modal (API-50)
  const [priorityModal, setPriorityModal] = useState<PriorityOverrideModalState | null>(null);
  const [overrideReason, setOverrideReason] = useState('');
  const [overrideReviewNote, setOverrideReviewNote] = useState('');
  const [overrideFieldErrors, setOverrideFieldErrors] = useState<Record<string, string>>({});
  const [overrideFormError, setOverrideFormError] = useState<string | null>(null);
  const [overrideSubmitting, setOverrideSubmitting] = useState(false);

  // Grant Targeted Extra Slot modal (API-86 for pending row)
  const [grantTarget, setGrantTarget] = useState<AdminRegistrationView | null>(null);
  const [grantReason, setGrantReason] = useState('');
  const [grantError, setGrantError] = useState<string | null>(null);
  const [grantSubmitting, setGrantSubmitting] = useState(false);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const reqIdRef = useRef(0);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const trimmed = searchInput.trim();
      if (trimmed !== qParam) {
        const next = new URLSearchParams(searchParams);
        if (hasMinSearchTermLength(trimmed)) {
          next.set('q', trimmed);
        } else if (trimmed.length === 0) {
          next.delete('q');
        } else {
          return;
        }
        next.set('page', '1');
        setSearchParams(next, { replace: true });
      }
    }, 300);
    return () => window.clearTimeout(timer);
  }, [searchInput, qParam, searchParams, setSearchParams]);

  const load = useCallback(async () => {
    const reqId = ++reqIdRef.current;
    await Promise.resolve();
    if (reqId !== reqIdRef.current) return;
    setLoading(true);
    setLoadError(null);
    try {
      const res = await apiFetch<ListResponse<AdminRegistrationView>>(
        '/api/v1/admin/registrations',
        {
          query: {
            ...(eventIdParam ? { event_id: eventIdParam } : {}),
            status,
            ...(lifecycle !== 'all' ? { lifecycle } : {}),
            ...(queueCategory !== 'all' ? { queue_category: queueCategory } : {}),
            ...(stalledOnly ? { stalled: true } : {}),
            ...(hasMinSearchTermLength(qParam) ? { q: qParam.trim() } : {}),
            sort,
            page,
            page_size: 20,
          },
        },
      );
      if (reqId !== reqIdRef.current) return;
      setResult(res);
      setNowMs(Date.now());
    } catch (err) {
      if (reqId !== reqIdRef.current) return;
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      if (reqId === reqIdRef.current) {
        setLoading(false);
      }
    }
  }, [eventIdParam, status, lifecycle, queueCategory, stalledOnly, qParam, sort, page]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void load();
    });
    return () => {
      active = false;
    };
  }, [load]);

  const updateParam = (patch: Record<string, string | null>) => {
    const next = new URLSearchParams(searchParams);
    for (const [key, val] of Object.entries(patch)) {
      if (!val) {
        next.delete(key);
      } else {
        next.set(key, val);
      }
    }
    if (!('page' in patch)) {
      next.set('page', '1');
    }
    setSearchParams(next);
  };

  const openPriorityOverrideModal = (
    item: AdminRegistrationView,
    rankOverride?: number | null,
    aheadOverride?: number | null,
  ) => {
    setPriorityModal({
      item,
      priorityRank: rankOverride ?? item.priority_rank ?? null,
      aheadCount: aheadOverride ?? item.ahead_count ?? null,
    });
    setOverrideReason('');
    setOverrideReviewNote('');
    setOverrideFieldErrors({});
    setOverrideFormError(null);
  };

  const handleQuickApprove = async (item: AdminRegistrationView) => {
    setApprovingId(item.id);
    setActionError(null);
    setActionSuccess(null);
    try {
      await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(item.id)}/approve`,
        {
          method: 'POST',
          body: {},
        },
      );
      setActionSuccess(
        `─É├ú ph├¬ duyß╗çt ─æ╞ín tham dß╗▒ cß╗ºa ${item.applicant.name} cho sß╗▒ kiß╗çn "${item.event.title}".`,
      );
      await load();
    } catch (err) {
      if (err instanceof ApiError && err.status === 409 && err.code === 'approval_priority_violation') {
        const rank = readErrorNumber(err.errors, 'priority_rank') ?? item.priority_rank ?? null;
        const ahead = readErrorNumber(err.errors, 'ahead_count') ?? item.ahead_count ?? null;
        openPriorityOverrideModal(item, rank, ahead);
        void load();
        return;
      }
      setActionError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && (err.status === 409 || err.status === 404)) {
        await load();
      }
    } finally {
      setApprovingId(null);
    }
  };

  const handlePriorityOverrideSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!priorityModal) return;
    setOverrideFieldErrors({});
    setOverrideFormError(null);

    const errs: Record<string, string> = {};
    const cleanReason = overrideReason.trim();
    const reasonLen = countChars(cleanReason);
    if (reasonLen < 1 || reasonLen > 500) {
      errs.override_reason = 'Vui l├▓ng nhß║¡p l├╜ do duyß╗çt v╞░ß╗út thß╗⌐ tß╗▒ ╞░u ti├¬n (1 ─æß║┐n 500 k├╜ tß╗▒).';
    }
    const noteErr = validateReviewNote(overrideReviewNote, false);
    if (noteErr) {
      errs.review_note = noteErr;
    }

    if (Object.keys(errs).length > 0) {
      setOverrideFieldErrors(errs);
      return;
    }

    const cleanNote = overrideReviewNote.trim();
    setOverrideSubmitting(true);
    try {
      await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(priorityModal.item.id)}/approve`,
        {
          method: 'POST',
          body: {
            override_priority: true,
            override_reason: cleanReason,
            ...(cleanNote ? { review_note: cleanNote } : {}),
          },
        },
      );
      const targetName = priorityModal.item.applicant.name;
      const targetTitle = priorityModal.item.event.title;
      setPriorityModal(null);
      setActionSuccess(
        `─É├ú ph├¬ duyß╗çt v╞░ß╗út thß╗⌐ tß╗▒ ╞░u ti├¬n cho ${targetName} tß║íi sß╗▒ kiß╗çn "${targetTitle}" (─æ├ú ghi nhß║¡t k├╜ kiß╗âm to├ín).`,
      );
      await load();
    } catch (err) {
      const fields = extractFieldErrors(err);
      setOverrideFieldErrors(fields);
      setOverrideFormError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        void load();
      }
    } finally {
      setOverrideSubmitting(false);
    }
  };

  const openGrantExtraModal = (item: AdminRegistrationView) => {
    setGrantTarget(item);
    setGrantReason('');
    setGrantError(null);
  };

  const handleGrantExtraSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!grantTarget) return;
    const cleanReason = grantReason.trim();
    const len = countChars(cleanReason);
    if (len < 1 || len > 500) {
      setGrantError('Vui l├▓ng nhß║¡p l├╜ do cß║Ñp suß║Ñt bß╗ò sung (1 ─æß║┐n 500 k├╜ tß╗▒).');
      return;
    }

    setGrantSubmitting(true);
    setGrantError(null);
    try {
      await apiFetch<GrantExtraSlotsResult>(
        `/api/v1/admin/events/${encodeURIComponent(grantTarget.event.id)}/extra-slots`,
        {
          method: 'POST',
          body: {
            registration_ids: [grantTarget.id],
            grant_reason: cleanReason,
          },
        },
      );
      const applicantName = grantTarget.applicant.name;
      setGrantTarget(null);
      setActionSuccess(
        `─É├ú cß║Ñp suß║Ñt bß╗ò sung ri├¬ng cho ${applicantName}. ─É╞ín vß║½n ß╗ƒ trß║íng th├íi chß╗¥ duyß╗çt ΓÇö h├úy nhß║Ñn Ph├¬ duyß╗çt ─æß╗â x├íc nhß║¡n chß╗ù v├á cß║Ñp v├⌐.`,
      );
      await load();
    } catch (err) {
      const fields = extractFieldErrors(err);
      setGrantError(fields.grant_reason ?? getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        void load();
      }
    } finally {
      setGrantSubmitting(false);
    }
  };

  const filteredEventTitle = eventIdParam
    ? result?.data.find((item) => item.event.id === eventIdParam)?.event.title
    : undefined;

  return {
    user, eventIdParam, status, lifecycle, queueCategory, stalledOnly, sort, searchInput,
    setSearchInput, result, loading, loadError, approvingId, actionSuccess, actionError,
    priorityModal, setPriorityModal, overrideReason, setOverrideReason, overrideReviewNote,
    setOverrideReviewNote, overrideFieldErrors, setOverrideFieldErrors, overrideFormError,
    overrideSubmitting, grantTarget, setGrantTarget, grantReason, setGrantReason, grantError,
    setGrantError, grantSubmitting, nowMs, load, updateParam, openPriorityOverrideModal,
    handleQuickApprove, openGrantExtraModal, handlePriorityOverrideSubmit, handleGrantExtraSubmit,
    filteredEventTitle,
  };
}

export type AdminRegistrationsQueueModel = ReturnType<typeof useAdminRegistrationsQueue>;

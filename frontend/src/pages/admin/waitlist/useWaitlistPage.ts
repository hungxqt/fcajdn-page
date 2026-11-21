import { useCallback, useMemo, type FormEvent } from 'react';
import { ApiError, apiFetch } from '../../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage, readErrorNumber } from '../../../lib/errors';
import { countChars } from '../../../lib/validation';
import type {
  AdminRegistrationView,
  GrantExtraSlotsResult,
  PromoteNextResult,
  WaitlistItemView,
} from '../../../types/api';
import type { WaitlistData, WaitlistDialog } from './useWaitlistData';

export function useWaitlistActions(data: WaitlistData) {
  const {
    eventId, result, dialog, dialogText, batchCount, grantTargets, grantReason, grantFifoReason,
    forceFifoOverride, setBusyId, setActionError, setSuccess, setDialog, setDialogText, setDialogError,
    setOverCapacityPrompt, setGrantTargets, setGrantReason, setGrantFifoReason, setForceFifoOverride,
    setGrantFieldErrors, setGrantFormError, setGrantSubmitting, setSelectedMap, isRowExpired, load,
  } = data;
  const promote = useCallback(async (item: WaitlistItemView, overrideReason?: string) => {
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
      setSuccess(
        `Moved ${item.user.name} to pending review. Approve the application in the attendee review queue. The seat is not confirmed yet.`,
      );
      await load();
    } catch (err) {
      if (dialog) {
        const fields = extractFieldErrors(err);
        setDialogError(fields.override_reason ?? getFriendlyErrorMessage(err));
      } else {
        setActionError(getFriendlyErrorMessage(err));
        if (err instanceof ApiError && err.status === 409) await load();
      }
    } finally {
      setBusyId(null);
    }
  }, [dialog, load, setActionError, setBusyId, setDialog, setDialogError, setSuccess]);

  const reject = async (item: WaitlistItemView, note: string) => {
    setBusyId(item.id);
    setDialogError(null);
    try {
      await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/waitlist/${encodeURIComponent(item.id)}/reject`,
        { method: 'POST', body: { review_note: note } },
      );
      setDialog(null);
      setSuccess(`Rejected the waitlist entry for ${item.user.name}.`);
      await load();
    } catch (err) {
      const fields = extractFieldErrors(err);
      setDialogError(fields.review_note ?? getFriendlyErrorMessage(err));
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
        `Moved ${res.promoted_count} people to pending review in FIFO order; ${res.remaining_eligible_waitlist_count} eligible people are still waiting. Seats are not confirmed until an admin approves.`,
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
      setActionError(getFriendlyErrorMessage(err));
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
      setActionError('Count must be a whole number from 1 to 50.');
      return;
    }
    await executePromoteNext(count, false);
  };

  const openGrantModal = useCallback((targets: WaitlistItemView[]) => {
    if (targets.length === 0) return;
    setGrantTargets(targets);
    setGrantReason('');
    setGrantFifoReason('');
    setForceFifoOverride(false);
    setGrantFieldErrors({});
    setGrantFormError(null);
  }, [setForceFifoOverride, setGrantFieldErrors, setGrantFifoReason, setGrantFormError, setGrantReason, setGrantTargets]);

  const batchNeedsFifoOverride = useMemo(() => {
    if (!grantTargets || grantTargets.length === 0) return false;
    if (forceFifoOverride) return true;
    const positions = grantTargets
      .map((t) => t.fifo_position)
      .filter((p): p is number => typeof p === 'number' && p >= 1);
    if (positions.length !== grantTargets.length) {
      // Unknown FIFO position on a waitlisted row — require override if can_promote_fifo is false on single row
      return grantTargets.some((t) => !t.can_promote_fifo);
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
      errs.grant_reason = 'Enter a reason for allocating the extra slot (1 to 500 characters).';
    }

    const cleanFifoReason = grantFifoReason.trim();
    if (batchNeedsFifoOverride) {
      const fifoLen = countChars(cleanFifoReason);
      if (fifoLen < 1 || fifoLen > 500) {
        errs.fifo_override_reason =
          'Enter a reason for skipping the waitlist FIFO order (1 to 500 characters).';
      }
    }

    if (Object.keys(errs).length > 0) {
      setGrantFieldErrors(errs);
      return;
    }

    const targetEventId = grantTargets[0].event_id;
    const registrationIds = grantTargets.map((t) => t.id);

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
      setSuccess(
        `Allocated ${res.granted_count} targeted extra slots and moved them to pending review. Give final approval in the attendee review queue. Seats are not confirmed yet.`,
      );
      await load();
    } catch (err) {
      if (err instanceof ApiError && err.code === 'waitlist_fifo_violation') {
        setForceFifoOverride(true);
        setGrantFormError(
          'An eligible applicant ahead in the waitlist was not selected in this batch. Enter a reason for skipping the FIFO order to confirm.',
        );
        return;
      }
      const fields = extractFieldErrors(err);
      setGrantFieldErrors(fields);
      setGrantFormError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        void load();
      }
    } finally {
      setGrantSubmitting(false);
    }
  };

  const openDialog = useCallback((next: WaitlistDialog) => {
    setDialog(next);
    setDialogText('');
    setDialogError(null);
  }, [setDialog, setDialogError, setDialogText]);

  const submitDialog = async (e: FormEvent) => {
    e.preventDefault();
    if (!dialog) return;
    const text = dialogText.trim();
    if (dialog.kind === 'override') {
      if (text.length < 1 || text.length > 500) {
        setDialogError('Enter a priority override reason (1 to 500 characters).');
        return;
      }
      await promote(dialog.item, text);
    } else {
      if (text.length < 1 || text.length > 1000) {
        setDialogError('Enter a rejection reason (1 to 1000 characters).');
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
      ? 'Event has ended. No more applicants can be moved from the waitlist.'
      : filteredEventSample.event_status === 'cancelled'
        ? 'Event was canceled. Applicants cannot be moved from the waitlist.'
        : filteredEventExpired
          ? 'Event has started. The waitlist has expired for moving to review.'
          : null
    : null;

  return {
    promote, reject, executePromoteNext, promoteNext, openGrantModal, batchNeedsFifoOverride,
    handleGrantSubmit, openDialog, submitDialog, filteredEventSample, filteredEventExpired,
    filteredEventLockedExplain,
  };
}

export function useWaitlistPage() {
  const data = useWaitlistData();
  const actions = useWaitlistActions(data);
  return { ...data, ...actions };
}

import { useWaitlistData } from './useWaitlistData';
export type WaitlistController = ReturnType<typeof useWaitlistPage>;

import { useCallback, useEffect, useState, type FormEvent } from 'react';
import { ApiError, apiFetch } from '../../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../../lib/errors';
import { countChars } from '../../../lib/validation';
import type {
  AdminEventCapacityView,
  EventView,
  ExtraSlotAllocationView,
  ExtraSlotStatusFilter,
  ListResponse,
} from '../../../types/api';

interface Options {
  eventId?: string;
  event: EventView | null;
  refreshEvent: () => Promise<void>;
  refreshAttendees: () => Promise<void>;
  setActionSuccess: (message: string | null) => void;
}

export function useEventCapacity({
  eventId,
  event,
  refreshEvent,
  refreshAttendees,
  setActionSuccess,
}: Options) {
  // Capacity breakdown (API-85) & Adjust modal (API-84)
  const [capacityBreakdown, setCapacityBreakdown] = useState<AdminEventCapacityView | null>(null);
  const [capacityError, setCapacityError] = useState<string | null>(null);
  const [adjustOpen, setAdjustOpen] = useState(false);
  const [adjustCapacityInput, setAdjustCapacityInput] = useState('');
  const [adjustVenueLimitInput, setAdjustVenueLimitInput] = useState('');
  const [adjustReasonInput, setAdjustReasonInput] = useState('');
  const [adjustFieldErrors, setAdjustFieldErrors] = useState<Record<string, string>>({});
  const [adjustFormError, setAdjustFormError] = useState<string | null>(null);
  const [adjustSubmitting, setAdjustSubmitting] = useState(false);

  // Targeted Extra-Slot Allocations (API-87) & Revoke modal (API-88)
  const [extraSlotFilter, setExtraSlotFilter] = useState<ExtraSlotStatusFilter>('all');
  const [extraSlotsPage, setExtraSlotsPage] = useState(1);
  const [extraSlots, setExtraSlots] = useState<ListResponse<ExtraSlotAllocationView> | null>(null);
  const [extraSlotsLoading, setExtraSlotsLoading] = useState(false);
  const [extraSlotsError, setExtraSlotsError] = useState<string | null>(null);
  const [revokeTarget, setRevokeTarget] = useState<ExtraSlotAllocationView | null>(null);
  const [revokeReason, setRevokeReason] = useState('');
  const [revokeError, setRevokeError] = useState<string | null>(null);
  const [revoking, setRevoking] = useState(false);

  const loadCapacityBreakdown = useCallback(async () => {
    if (!eventId) return;
    await Promise.resolve();
    setCapacityError(null);
    try {
      const res = await apiFetch<AdminEventCapacityView>(
        `/api/v1/admin/events/${encodeURIComponent(eventId)}/capacity`,
      );
      if (res && typeof res.base_capacity === 'number') {
        setCapacityBreakdown(res);
      }
    } catch (err) {
      if (err instanceof ApiError && err.status === 404) {
        setCapacityBreakdown(null);
        return;
      }
      setCapacityError(getFriendlyErrorMessage(err));
    }
  }, [eventId]);

  const loadExtraSlots = useCallback(async () => {
    if (!eventId) return;
    await Promise.resolve();
    setExtraSlotsLoading(true);
    setExtraSlotsError(null);
    try {
      const res = await apiFetch<ListResponse<ExtraSlotAllocationView>>(
        `/api/v1/admin/events/${encodeURIComponent(eventId)}/extra-slots`,
        {
          query: {
            status: extraSlotFilter,
            page: extraSlotsPage,
            page_size: 20,
          },
        },
      );
      if (res && Array.isArray(res.data)) {
        setExtraSlots(res);
      }
    } catch (err) {
      if (err instanceof ApiError && err.status === 404) {
        setExtraSlots(null);
        return;
      }
      setExtraSlotsError(getFriendlyErrorMessage(err));
    } finally {
      setExtraSlotsLoading(false);
    }
  }, [eventId, extraSlotFilter, extraSlotsPage]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadCapacityBreakdown();
    });
    return () => {
      active = false;
    };
  }, [loadCapacityBreakdown]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadExtraSlots();
    });
    return () => {
      active = false;
    };
  }, [loadExtraSlots]);

  const openAdjustModal = () => {
    if (!event) return;
    const baseCap = capacityBreakdown?.base_capacity ?? event.capacity;
    const currentVenueLimit = capacityBreakdown?.venue_capacity_limit ?? null;
    setAdjustCapacityInput(String(baseCap));
    setAdjustVenueLimitInput(currentVenueLimit !== null ? String(currentVenueLimit) : '');
    setAdjustReasonInput('');
    setAdjustFieldErrors({});
    setAdjustFormError(null);
    setAdjustOpen(true);
  };

  const handleAdjustCapacitySubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!event) return;
    setAdjustFieldErrors({});
    setAdjustFormError(null);

    const errs: Record<string, string> = {};
    const capNum = Number(adjustCapacityInput);
    if (!Number.isInteger(capNum) || capNum < 1 || capNum > 100000) {
      errs.capacity = 'General capacity must be a whole number from 1 to 100000.';
    }

    let venueLimitPayload: number | null | undefined = undefined;
    const trimmedVenue = adjustVenueLimitInput.trim();
    const currentVenueLimit = capacityBreakdown?.venue_capacity_limit ?? null;
    if (trimmedVenue === '') {
      if (currentVenueLimit !== null) {
        venueLimitPayload = null;
      }
    } else {
      const parsedLimit = Number(trimmedVenue);
      if (!Number.isInteger(parsedLimit) || parsedLimit < 1 || parsedLimit > 100000) {
        errs.venue_capacity_limit = 'Venue capacity limit must be a whole number from 1 to 100000.';
      } else {
        venueLimitPayload = parsedLimit;
      }
    }

    const trimmedReason = adjustReasonInput.trim();
    const reasonLen = countChars(trimmedReason);
    if (reasonLen < 1 || reasonLen > 500) {
      errs.reason = 'Enter a reason for the capacity change (1 to 500 characters).';
    }

    if (Object.keys(errs).length > 0) {
      setAdjustFieldErrors(errs);
      return;
    }

    setAdjustSubmitting(true);
    try {
      const updatedBreakdown = await apiFetch<AdminEventCapacityView>(
        `/api/v1/admin/events/${encodeURIComponent(event.id)}/capacity`,
        {
          method: 'PATCH',
          body: {
            capacity: capNum,
            ...(venueLimitPayload !== undefined ? { venue_capacity_limit: venueLimitPayload } : {}),
            reason: trimmedReason,
          },
        },
      );
      setCapacityBreakdown(updatedBreakdown);
      setAdjustOpen(false);
      const promotedNote =
        updatedBreakdown.auto_promoted_count > 0
          ? ` Automatically moved ${updatedBreakdown.auto_promoted_count} applicants from the waitlist to pending review (slots not yet confirmed).`
          : '';
      setActionSuccess(
        `Updated general capacity to ${updatedBreakdown.base_capacity}.${promotedNote}`,
      );
      void refreshEvent();
      void refreshAttendees();
    } catch (err) {
      const fields = extractFieldErrors(err);
      setAdjustFieldErrors(fields);
      setAdjustFormError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        void loadCapacityBreakdown();
      }
    } finally {
      setAdjustSubmitting(false);
    }
  };

  const openRevokeModal = (alloc: ExtraSlotAllocationView) => {
    setRevokeTarget(alloc);
    setRevokeReason('');
    setRevokeError(null);
  };

  const handleRevokeSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!revokeTarget) return;
    const cleanReason = revokeReason.trim();
    const len = countChars(cleanReason);
    if (len < 1 || len > 500) {
      setRevokeError('Enter a reason for revoking the extra slot (1 to 500 characters).');
      return;
    }

    const allocId = revokeTarget.id || revokeTarget.allocation_id || '';
    setRevoking(true);
    setRevokeError(null);
    try {
      await apiFetch<ExtraSlotAllocationView>(
        `/api/v1/admin/extra-slots/${encodeURIComponent(allocId)}/revoke`,
        {
          method: 'POST',
          body: { reason: cleanReason },
        },
      );
      const beneficiaryName = revokeTarget.beneficiary.name;
      setRevokeTarget(null);
      setRevokeReason('');
      setActionSuccess(
        `Revoked the extra slot for ${beneficiaryName}. The application stays pending review on general capacity.`,
      );
      await Promise.all([
        loadCapacityBreakdown(),
        loadExtraSlots(),
        refreshEvent(),
        refreshAttendees(),
      ]);
    } catch (err) {
      const fields = extractFieldErrors(err);
      setRevokeError(fields.reason ?? getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        void loadCapacityBreakdown();
        void loadExtraSlots();
      }
    } finally {
      setRevoking(false);
    }
  };

  return {
    capacityBreakdown,
    capacityError,
    adjustOpen,
    setAdjustOpen,
    adjustCapacityInput,
    setAdjustCapacityInput,
    adjustVenueLimitInput,
    setAdjustVenueLimitInput,
    adjustReasonInput,
    setAdjustReasonInput,
    adjustFieldErrors,
    setAdjustFieldErrors,
    adjustFormError,
    adjustSubmitting,
    extraSlotFilter,
    setExtraSlotFilter,
    setExtraSlotsPage,
    extraSlots,
    extraSlotsLoading,
    extraSlotsError,
    revokeTarget,
    setRevokeTarget,
    revokeReason,
    setRevokeReason,
    revokeError,
    setRevokeError,
    revoking,
    loadCapacityBreakdown,
    loadExtraSlots,
    openAdjustModal,
    handleAdjustCapacitySubmit,
    openRevokeModal,
    handleRevokeSubmit,
  };
}

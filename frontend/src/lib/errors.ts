import { getCurrentLocale, translate } from '../i18n/localeStore';
import type { Locale } from '../i18n/types';
import { vi } from '../i18n/vi';
import { ApiError } from './api';
import type { FieldValidationError } from '../types/api';

function lookupErrorCodeMessage(code: string, locale: Locale): string | null {
  if (Object.prototype.hasOwnProperty.call(vi.errors.codes, code)) {
    return translate(locale, `errors.codes.${code}`);
  }
  return null;
}

function lookupFallbackValidationMessage(code: string, locale: Locale): string | null {
  if (Object.prototype.hasOwnProperty.call(vi.errors.validationFallback, code)) {
    return translate(locale, `errors.validationFallback.${code}`);
  }
  return null;
}

export function readErrorNumber(
  errors: Record<string, unknown> | undefined,
  key: string,
): number | null {
  if (!errors) return null;
  const raw = errors[key];
  if (typeof raw === 'number' && Number.isFinite(raw)) return raw;
  if (typeof raw === 'string' && raw.trim() !== '') {
    const parsed = Number(raw);
    if (Number.isFinite(parsed)) return parsed;
  }
  if (Array.isArray(raw) && raw.length > 0) {
    const first = raw[0] as Partial<FieldValidationError> | undefined;
    if (typeof first?.code === 'string' && first.code.trim() !== '') {
      const parsed = Number(first.code);
      if (Number.isFinite(parsed)) return parsed;
    }
  }
  return null;
}

function getContextualErrorMessage(err: ApiError, locale: Locale): string | null {
  const reason = err.errors && typeof err.errors.reason === 'string' ? err.errors.reason : null;

  if (err.code === 'event_not_open_for_registration' && reason) {
    switch (reason) {
      case 'started':
        return translate(locale, 'errors.context.eventNotOpenRegStarted');
      case 'registration_closed':
        return translate(locale, 'errors.context.eventNotOpenRegClosed');
      case 'cancelled':
        return translate(locale, 'errors.context.eventNotOpenRegCancelled');
      case 'completed':
        return translate(locale, 'errors.context.eventNotOpenRegCompleted');
      default:
        break;
    }
  }

  if (err.code === 'event_not_open_for_speaker_applications' && reason) {
    switch (reason) {
      case 'disabled':
        return translate(locale, 'errors.context.eventNotOpenSpeakerDisabled');
      case 'closed':
        return translate(locale, 'errors.context.eventNotOpenSpeakerClosed');
      case 'started':
        return translate(locale, 'errors.context.eventNotOpenSpeakerStarted');
      case 'cancelled':
        return translate(locale, 'errors.context.eventNotOpenSpeakerCancelled');
      case 'completed':
        return translate(locale, 'errors.context.eventNotOpenSpeakerCompleted');
      default:
        break;
    }
  }

  if (err.code === 'rate_limited' || err.code === 'too_many_requests') {
    const secs =
      readErrorNumber(err.errors, 'retry_after_seconds') ??
      (typeof err.retryAfterSeconds === 'number' && Number.isFinite(err.retryAfterSeconds)
        ? err.retryAfterSeconds
        : null);
    if (secs !== null && secs > 0) {
      return translate(locale, 'errors.context.rateLimitedSeconds', { seconds: secs });
    }
  }

  if (err.code === 'application_limit_reached') {
    const limit = err.errors && typeof err.errors.limit === 'number' ? err.errors.limit : null;
    if (limit !== null) {
      return translate(locale, 'errors.context.appLimitCount', { limit });
    }
  }

  if (err.code === 'invalid_request' && err.errors) {
    const ifMatch = err.errors.if_match;
    if (Array.isArray(ifMatch) && ifMatch.length > 0) {
      const first = ifMatch[0] as Partial<FieldValidationError> | undefined;
      if (first?.code) {
        const mapped = lookupErrorCodeMessage(first.code, locale);
        if (mapped) return mapped;
      }
    }
  }

  if (err.code === 'service_unavailable' && err.errors && typeof err.errors.upload === 'object' && err.errors.upload) {
    const uploadInfo = err.errors.upload as Record<string, unknown>;
    if (uploadInfo.state === 'retired') {
      return translate(locale, 'errors.context.uploadRetiredRetry');
    }
  }

  if (err.code === 'check_in_unavailable' && reason) {
    switch (reason) {
      case 'not_published':
        return translate(locale, 'errors.context.checkInNotPublished');
      case 'cancelled':
        return translate(locale, 'errors.context.checkInCancelled');
      case 'completed':
        return translate(locale, 'errors.context.checkInCompleted');
      case 'not_open':
        return translate(locale, 'errors.context.checkInNotOpen');
      case 'ended':
        return translate(locale, 'errors.context.checkInEnded');
      default:
        break;
    }
  }

  if (err.code === 'session_schedule_out_of_bounds') {
    const count =
      err.errors && typeof err.errors.out_of_bounds_count === 'number'
        ? err.errors.out_of_bounds_count
        : null;
    if (count !== null && count > 0) {
      return translate(locale, 'errors.context.sessionBoundsCount', { count });
    }
  }

  if (err.code === 'slides_not_available' && reason) {
    switch (reason) {
      case 'event_cancelled':
      case 'cancelled':
        return translate(locale, 'errors.context.slidesCancelled');
      case 'event_not_started':
      case 'not_started':
        return translate(locale, 'errors.context.slidesNotStarted');
      case 'not_shared':
        return translate(locale, 'errors.context.slidesNotShared');
      default:
        break;
    }
  }

  if (err.code === 'feedback_unavailable' && reason) {
    switch (reason) {
      case 'event_cancelled':
      case 'cancelled':
        return translate(locale, 'errors.context.feedbackCancelled');
      case 'event_not_ended':
      case 'not_ended':
        return translate(locale, 'errors.context.feedbackNotEnded');
      default:
        break;
    }
  }

  if (err.code === 'announcement_unavailable' && reason) {
    switch (reason) {
      case 'feature_disabled':
        return translate(locale, 'errors.context.announcementDisabled');
      case 'event_cancelled':
        return translate(locale, 'errors.context.announcementCancelled');
      case 'event_not_published':
        return translate(locale, 'errors.context.announcementNotPublished');
      default:
        break;
    }
  }

  if (err.code === 'announcement_rate_limited' && err.errors) {
    const retryAfter = readErrorNumber(err.errors, 'retry_after_seconds');
    const limit = readErrorNumber(err.errors, 'limit');
    if (reason === 'window_cap' && limit !== null && retryAfter !== null) {
      return translate(locale, 'errors.context.announcementRateWindowCap', {
        limit,
        seconds: retryAfter,
      });
    }
    if (retryAfter !== null) {
      return translate(locale, 'errors.context.announcementRateWait', { seconds: retryAfter });
    }
  }

  if (err.code === 'approval_priority_violation' && err.errors) {
    const rank = readErrorNumber(err.errors, 'priority_rank');
    const ahead = readErrorNumber(err.errors, 'ahead_count');
    if (rank !== null && ahead !== null && ahead > 0) {
      return translate(locale, 'errors.context.priorityViolation', { rank, ahead });
    }
  }

  if (err.code === 'over_capacity_confirmation_required' && err.errors) {
    const cand = readErrorNumber(err.errors, 'candidate_promote_count');
    const open = readErrorNumber(err.errors, 'open_general_review_slots');
    const over =
      readErrorNumber(err.errors, 'over_capacity_count') ??
      (cand !== null && open !== null ? Math.max(1, cand - open) : null);
    if (cand !== null && open !== null && over !== null) {
      return translate(locale, 'errors.context.overCapacityConfirm', { cand, open, over });
    }
  }

  if (err.code === 'pending_backlog_limit_reached' && err.errors) {
    const maxAdd = readErrorNumber(err.errors, 'max_allowed_additional');
    if (maxAdd !== null) {
      return maxAdd > 0
        ? translate(locale, 'errors.context.backlogLimitAdditional', { max: maxAdd })
        : translate(locale, 'errors.context.backlogLimitFull');
    }
    const cap = readErrorNumber(err.errors, 'effective_pending_cap');
    if (cap !== null) {
      return translate(locale, 'errors.context.backlogLimitCap', { cap });
    }
  }

  if (err.code === 'capacity_exceeds_venue_limit' && err.errors) {
    const limit =
      readErrorNumber(err.errors, 'venue_capacity_limit') ??
      readErrorNumber(err.errors, 'effective_venue_limit');
    const eff = readErrorNumber(err.errors, 'effective_capacity');
    if (limit !== null && eff !== null) {
      return translate(locale, 'errors.context.venueLimitBoth', { eff, limit });
    }
    if (limit !== null) {
      return translate(locale, 'errors.context.venueLimitOnly', { limit });
    }
  }

  if (err.code === 'capacity_below_registrations' && err.errors) {
    const gen = readErrorNumber(err.errors, 'general_registered_count');
    if (gen !== null) {
      return translate(locale, 'errors.context.capacityBelowGeneral', { count: gen });
    }
  }

  if (err.code === 'extra_slot_not_revocable' && err.errors) {
    const current =
      typeof err.errors.current_status === 'string' ? err.errors.current_status : null;
    if (current === 'consumed') {
      return translate(locale, 'errors.context.extraSlotConsumed');
    }
    if (current === 'expired') {
      return translate(locale, 'errors.context.extraSlotExpired');
    }
    if (current === 'revoked') {
      return translate(locale, 'errors.context.extraSlotRevoked');
    }
  }

  return null;
}

export const CHECK_IN_UNCERTAIN_RETRY_MESSAGE = translate(
  'vi',
  'errors.context.checkInUncertainRetry',
);

export function getCheckInUncertainRetryMessage(locale: Locale = getCurrentLocale()): string {
  return translate(locale, 'errors.context.checkInUncertainRetry');
}

export function isUncertainCheckInError(err: unknown): boolean {
  if (err instanceof DOMException && err.name === 'AbortError') {
    return true;
  }
  if (err instanceof ApiError) {
    return (
      err.status === 0 ||
      err.code === 'network_error' ||
      err.status === 408 ||
      err.code === 'http_408' ||
      err.status === 502 ||
      err.code === 'http_502' ||
      err.status === 504 ||
      err.code === 'http_504'
    );
  }
  return false;
}

export function getCheckInErrorMessage(
  err: unknown,
  locale: Locale = getCurrentLocale(),
): string {
  if (isUncertainCheckInError(err)) {
    return getCheckInUncertainRetryMessage(locale);
  }
  const base = getFriendlyErrorMessage(err, locale);
  if (
    err instanceof ApiError &&
    typeof err.retryAfterSeconds === 'number' &&
    Number.isFinite(err.retryAfterSeconds) &&
    err.retryAfterSeconds > 0
  ) {
    return translate(locale, 'errors.context.retryAfterSuffix', {
      base,
      seconds: err.retryAfterSeconds,
    });
  }
  return base;
}

export function getFriendlyErrorMessage(
  err: unknown,
  locale: Locale = getCurrentLocale(),
): string {
  if (err instanceof ApiError) {
    if (err.code === 'validation_failed' && err.errors) {
      for (const [field, value] of Object.entries(err.errors)) {
        if (Array.isArray(value) && value.length > 0) {
          const first = value[0] as Partial<FieldValidationError> | string;
          if (typeof first === 'object' && first) {
            if (
              (field === 'overall_rating' || field === 'rating') &&
              (first.code === 'out_of_range' || first.code === 'range')
            ) {
              return translate(locale, 'errors.context.ratingRange');
            }
            const mappedCode = first.code ? lookupErrorCodeMessage(first.code, locale) : null;
            if (mappedCode) {
              return mappedCode;
            }
            if (locale === 'en') {
              const fallbackEn = first.code
                ? lookupFallbackValidationMessage(first.code, locale)
                : null;
              if (fallbackEn) return fallbackEn;
              if (first.message) return first.message;
            } else {
              if (first.message) return first.message;
              const fallbackVi = first.code
                ? lookupFallbackValidationMessage(first.code, locale)
                : null;
              if (fallbackVi) return fallbackVi;
            }
          }
        }
      }
    }
    if (err.code === 'event_full' && err.errors) {
      const seatsRemaining = Number(err.errors.seats_remaining);
      const requestedCount = Number(err.errors.requested_count);
      if (Number.isFinite(seatsRemaining) && Number.isFinite(requestedCount)) {
        return translate(locale, 'errors.context.seatsRemainingMismatch', {
          seats: seatsRemaining,
          requested: requestedCount,
        });
      }
    }
    if (
      err.code === 'invalid_state_transition' &&
      err.errors &&
      Array.isArray(err.errors.conflicting_registrations)
    ) {
      const count = err.errors.conflicting_registrations.length;
      if (count > 0) {
        return translate(locale, 'errors.context.batchConflictingState', { count });
      }
    }
    if (
      err.code === 'applicant_not_active' &&
      err.errors &&
      Array.isArray(err.errors.registration_ids)
    ) {
      const count = err.errors.registration_ids.length;
      if (count > 0) {
        return translate(locale, 'errors.context.batchApplicantsInactive', { count });
      }
    }
    const contextual = getContextualErrorMessage(err, locale);
    if (contextual) {
      return contextual;
    }
    const mapped = lookupErrorCodeMessage(err.code, locale);
    if (mapped) {
      return mapped;
    }
    return err.description || translate(locale, 'errors.context.fallbackCodeError', { code: err.code });
  }
  if (err instanceof Error) {
    return err.message;
  }
  return translate(locale, 'errors.context.unknownError');
}

export function extractFieldErrors(
  err: unknown,
  locale: Locale = getCurrentLocale(),
): Record<string, string> {
  if (!(err instanceof ApiError) || !err.errors) {
    return {};
  }
  const result: Record<string, string> = {};
  for (const [field, value] of Object.entries(err.errors)) {
    if (Array.isArray(value) && value.length > 0) {
      const first = value[0] as Partial<FieldValidationError> | string;
      if (typeof first === 'string') {
        result[field] = first;
      } else if (
        first &&
        (field === 'overall_rating' || field === 'rating') &&
        (first.code === 'out_of_range' || first.code === 'range')
      ) {
        result[field] = translate(locale, 'errors.context.ratingRange');
      } else if (locale === 'en' && first && typeof first.code === 'string') {
        result[field] =
          lookupErrorCodeMessage(first.code, locale) ??
          lookupFallbackValidationMessage(first.code, locale) ??
          (typeof first.message === 'string' && first.message ? first.message : first.code);
      } else if (first && typeof first.message === 'string' && first.message) {
        result[field] = first.message;
      } else if (first && typeof first.code === 'string') {
        result[field] =
          lookupErrorCodeMessage(first.code, locale) ??
          lookupFallbackValidationMessage(first.code, locale) ??
          first.code;
      }
    } else if (typeof value === 'string') {
      result[field] = value;
    }
  }
  return result;
}

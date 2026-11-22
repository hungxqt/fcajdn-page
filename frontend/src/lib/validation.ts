import { getCurrentLocale, translate } from '../i18n/localeStore';
import type { Locale } from '../i18n/types';

export const MAX_SLIDE_SIZE_BYTES = 26_214_400; // 25 MiB
export const REGISTRATION_REASON_MIN = 10;
export const REGISTRATION_REASON_MAX = 1000;
export const REVIEW_NOTE_MAX = 1000;

const ALLOWED_SLIDE_EXTENSIONS = ['.pdf', '.pptx'];
const ALLOWED_SLIDE_MIME_TYPES = new Set([
  'application/pdf',
  'application/vnd.openxmlformats-officedocument.presentationml.presentation',
]);

export function validateEmail(email: string, locale: Locale = getCurrentLocale()): string | null {
  const trimmed = email.trim();
  if (!trimmed) return translate(locale, 'validation.emailRequired');
  if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(trimmed)) {
    return translate(locale, 'validation.emailInvalid');
  }
  return null;
}

export function validatePassword(
  password: string,
  locale: Locale = getCurrentLocale(),
): string | null {
  if (!password) return translate(locale, 'validation.passwordRequired');
  if (password.length < 12) return translate(locale, 'validation.passwordMin');
  if (password.length > 128) return translate(locale, 'validation.passwordMax');
  return null;
}

export function validateName(name: string, locale: Locale = getCurrentLocale()): string | null {
  const trimmed = name.trim();
  if (trimmed.length < 2) return translate(locale, 'validation.nameMin');
  if (trimmed.length > 100) return translate(locale, 'validation.nameMax');
  return null;
}

export function parseTagsInput(
  raw: string,
  locale: Locale = getCurrentLocale(),
): { tags: string[]; error: string | null } {
  const parts = raw
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean);
  const unique = Array.from(new Set(parts));
  if (unique.length > 10) {
    return { tags: unique, error: translate(locale, 'validation.tagsMaxCount') };
  }
  for (const tag of unique) {
    if (tag.length < 2 || tag.length > 50) {
      return { tags: unique, error: translate(locale, 'validation.tagLength', { tag }) };
    }
  }
  return { tags: unique, error: null };
}

export function validateSlideFile(file: File, locale: Locale = getCurrentLocale()): string | null {
  if (file.size <= 0) {
    return translate(locale, 'validation.slideEmpty');
  }
  if (file.size > MAX_SLIDE_SIZE_BYTES) {
    return translate(locale, 'validation.slideTooLarge');
  }
  const lowerName = file.name.toLowerCase();
  const hasAllowedExtension = ALLOWED_SLIDE_EXTENSIONS.some((ext) => lowerName.endsWith(ext));
  if (!hasAllowedExtension) {
    return translate(locale, 'validation.slideExtension');
  }
  if (file.type && !ALLOWED_SLIDE_MIME_TYPES.has(file.type)) {
    // Allow empty or generic octet-stream when browser cannot infer .pptx MIME reliably.
    if (file.type !== 'application/octet-stream') {
      return translate(locale, 'validation.slideMime');
    }
  }
  return null;
}

export function resolveSlideContentType(file: File): string {
  const lower = file.name.toLowerCase();
  if (lower.endsWith('.pdf')) return 'application/pdf';
  if (lower.endsWith('.pptx')) {
    return 'application/vnd.openxmlformats-officedocument.presentationml.presentation';
  }
  return file.type || 'application/octet-stream';
}

export function countChars(value: string): number {
  return Array.from(value).length;
}

export function validateRegistrationReason(
  reason: string,
  locale: Locale = getCurrentLocale(),
): string | null {
  if (reason.includes('\0')) {
    return translate(locale, 'validation.regReasonNul');
  }
  const trimmed = reason.trim();
  const length = countChars(trimmed);
  if (length === 0) {
    return translate(locale, 'validation.regReasonRequired');
  }
  if (length < REGISTRATION_REASON_MIN) {
    return translate(locale, 'validation.regReasonMin', { min: REGISTRATION_REASON_MIN });
  }
  if (length > REGISTRATION_REASON_MAX) {
    return translate(locale, 'validation.regReasonMax', { max: REGISTRATION_REASON_MAX });
  }
  return null;
}

export function validateReviewNote(
  note: string,
  required: boolean,
  locale: Locale = getCurrentLocale(),
): string | null {
  if (note.includes('\0')) {
    return translate(locale, 'validation.reviewNoteNul');
  }
  const trimmed = note.trim();
  const length = countChars(trimmed);
  if (required && length === 0) {
    return translate(locale, 'validation.reviewNoteRequired', { max: REVIEW_NOTE_MAX });
  }
  if (length > REVIEW_NOTE_MAX) {
    return translate(locale, 'validation.reviewNoteMax', { max: REVIEW_NOTE_MAX });
  }
  return null;
}

export const HEADLINE_MAX_LENGTH = 160;
export const SPEAKER_BIO_MAX_LENGTH = 2000;
export const PROFILE_URL_MAX_LENGTH = 512;

export function validateHeadline(value: string, locale: Locale = getCurrentLocale()): string | null {
  if (value.includes('\0')) {
    return translate(locale, 'validation.headlineNul');
  }
  const trimmed = value.trim();
  if (trimmed && countChars(trimmed) > HEADLINE_MAX_LENGTH) {
    return translate(locale, 'validation.headlineMax', { max: HEADLINE_MAX_LENGTH });
  }
  return null;
}

export function validateSpeakerBio(
  value: string,
  locale: Locale = getCurrentLocale(),
): string | null {
  if (value.includes('\0')) {
    return translate(locale, 'validation.speakerBioNul');
  }
  const trimmed = value.trim();
  if (trimmed && countChars(trimmed) > SPEAKER_BIO_MAX_LENGTH) {
    return translate(locale, 'validation.speakerBioMax', { max: SPEAKER_BIO_MAX_LENGTH });
  }
  return null;
}

/**
 * Validates an optional external profile URL requiring strict `https://` scheme and max length 512.
 * Empty / whitespace-only input is considered cleared (valid).
 */
export function validateHttpsProfileUrl(
  value: string,
  label?: string,
  locale: Locale = getCurrentLocale(),
): string | null {
  const resolvedLabel = label ?? translate(locale, 'validation.defaultLinkLabel');
  if (value.includes('\0')) {
    return translate(locale, 'validation.urlNul', { label: resolvedLabel });
  }
  const trimmed = value.trim();
  if (!trimmed) return null;
  if (countChars(trimmed) > PROFILE_URL_MAX_LENGTH) {
    return translate(locale, 'validation.urlMax', {
      label: resolvedLabel,
      max: PROFILE_URL_MAX_LENGTH,
    });
  }
  if (/\s/.test(trimmed) || !/^https:\/\//i.test(trimmed)) {
    return translate(locale, 'validation.urlHttps', { label: resolvedLabel });
  }
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== 'https:' || !parsed.hostname) {
      return translate(locale, 'validation.urlHttps', { label: resolvedLabel });
    }
    return null;
  } catch {
    return translate(locale, 'validation.urlFormat', { label: resolvedLabel });
  }
}

/**
 * Sanitizes external speaker profile URLs before rendering into `<a href>`.
 * Returns `null` for non-https schemes (`http:`, `javascript:`, `data:`, malformed, or > 512 chars).
 */
export function toSafeHttpsHref(value: string | null | undefined): string | null {
  if (typeof value !== 'string' || value.includes('\0')) return null;
  const trimmed = value.trim();
  if (!trimmed || countChars(trimmed) > PROFILE_URL_MAX_LENGTH || /\s/.test(trimmed)) {
    return null;
  }
  if (!/^https:\/\//i.test(trimmed)) {
    return null;
  }
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== 'https:' || !parsed.hostname) {
      return null;
    }
    return parsed.href;
  } catch {
    return null;
  }
}

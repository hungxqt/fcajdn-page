export const MAX_SLIDE_SIZE_BYTES = 26_214_400; // 25 MiB
export const REGISTRATION_REASON_MIN = 10;
export const REGISTRATION_REASON_MAX = 1000;
export const REVIEW_NOTE_MAX = 1000;

const ALLOWED_SLIDE_EXTENSIONS = ['.pdf', '.pptx'];
const ALLOWED_SLIDE_MIME_TYPES = new Set([
  'application/pdf',
  'application/vnd.openxmlformats-officedocument.presentationml.presentation',
]);

export function validateEmail(email: string): string | null {
  const trimmed = email.trim();
  if (!trimmed) return 'Enter your email address.';
  if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(trimmed)) return 'Enter a valid email address.';
  return null;
}

export function validatePassword(password: string): string | null {
  if (!password) return 'Enter your password.';
  if (password.length < 12) return 'The password must be at least 12 characters.';
  if (password.length > 128) return 'The password must be no more than 128 characters.';
  return null;
}

export function validateName(name: string): string | null {
  const trimmed = name.trim();
  if (trimmed.length < 2) return 'The name must be at least 2 characters.';
  if (trimmed.length > 100) return 'The name must be no more than 100 characters.';
  return null;
}

export function parseTagsInput(raw: string): { tags: string[]; error: string | null } {
  const parts = raw.split(',').map((s) => s.trim()).filter(Boolean);
  const unique = Array.from(new Set(parts));
  if (unique.length > 10) return { tags: unique, error: 'Enter no more than 10 tags.' };
  for (const tag of unique) {
    if (tag.length < 2 || tag.length > 50) {
      return { tags: unique, error: `The tag "${tag}" must be between 2 and 50 characters.` };
    }
  }
  return { tags: unique, error: null };
}

export function validateSlideFile(file: File): string | null {
  if (file.size <= 0) return 'Select a non-empty file.';
  if (file.size > MAX_SLIDE_SIZE_BYTES) return 'The file exceeds the 25 MB size limit.';
  const lowerName = file.name.toLowerCase();
  const hasAllowedExtension = ALLOWED_SLIDE_EXTENSIONS.some((ext) => lowerName.endsWith(ext));
  if (!hasAllowedExtension) return 'Only .pdf and .pptx files are accepted.';
  if (file.type && !ALLOWED_SLIDE_MIME_TYPES.has(file.type)) {
    if (file.type !== 'application/octet-stream') {
      return 'The file MIME type is not supported. Select a .pdf or .pptx file.';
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

export function validateRegistrationReason(reason: string): string | null {
  if (reason.includes('\0')) return 'The participation reason contains an invalid character.';
  const length = countChars(reason.trim());
  if (length === 0) return 'Enter why you want to attend this event.';
  if (length < REGISTRATION_REASON_MIN) {
    return `The participation reason must be at least ${REGISTRATION_REASON_MIN} characters.`;
  }
  if (length > REGISTRATION_REASON_MAX) {
    return `The participation reason must be no more than ${REGISTRATION_REASON_MAX} characters.`;
  }
  return null;
}

export function validateReviewNote(note: string, required: boolean): string | null {
  if (note.includes('\0')) return 'The review note contains an invalid character.';
  const length = countChars(note.trim());
  if (required && length === 0) {
    return `Enter a rejection reason of no more than ${REVIEW_NOTE_MAX} characters.`;
  }
  if (length > REVIEW_NOTE_MAX) {
    return `The review note must be no more than ${REVIEW_NOTE_MAX} characters.`;
  }
  return null;
}

export const HEADLINE_MAX_LENGTH = 160;
export const SPEAKER_BIO_MAX_LENGTH = 2000;
export const PROFILE_URL_MAX_LENGTH = 512;

export function validateHeadline(value: string): string | null {
  if (value.includes('\0')) {
    return 'Headline contains an invalid character.';
  }
  const trimmed = value.trim();
  if (trimmed && countChars(trimmed) > HEADLINE_MAX_LENGTH) {
    return `Headline must be no more than ${HEADLINE_MAX_LENGTH} characters.`;
  }
  return null;
}

export function validateSpeakerBio(value: string): string | null {
  if (value.includes('\0')) {
    return 'Speaker bio contains an invalid character.';
  }
  const trimmed = value.trim();
  if (trimmed && countChars(trimmed) > SPEAKER_BIO_MAX_LENGTH) {
    return `Speaker bio must be no more than ${SPEAKER_BIO_MAX_LENGTH} characters.`;
  }
  return null;
}

/**
 * Validates an optional external profile URL requiring strict `https://` scheme and max length 512.
 * Empty / whitespace-only input is considered cleared (valid).
 */
export function validateHttpsProfileUrl(value: string, label = 'Link'): string | null {
  if (value.includes('\0')) {
    return `${label} contains an invalid character.`;
  }
  const trimmed = value.trim();
  if (!trimmed) return null;
  if (countChars(trimmed) > PROFILE_URL_MAX_LENGTH) {
    return `${label} must be no more than ${PROFILE_URL_MAX_LENGTH} characters.`;
  }
  if (/\s/.test(trimmed) || !/^https:\/\//i.test(trimmed)) {
    return `${label} must be a valid URL starting with https://.`;
  }
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== 'https:' || !parsed.hostname) {
      return `${label} must be a valid URL starting with https://.`;
    }
    return null;
  } catch {
    return `${label} must be a valid https:// URL.`;
  }
}

/**
 * Sanitizes external speaker profile or resource URLs before rendering into `<a href>`.
 * Returns `null` for non-https schemes (`http:`, `javascript:`, `data:`, malformed, or exceeding `maxLength` chars).
 */
export function toSafeHttpsHref(
  value: string | null | undefined,
  maxLength = PROFILE_URL_MAX_LENGTH,
): string | null {
  if (typeof value !== 'string' || value.includes('\0')) return null;
  const trimmed = value.trim();
  if (!trimmed || countChars(trimmed) > maxLength || /\s/.test(trimmed)) {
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

export const EVENT_DESCRIPTION_MAX = 20_000;
export const EVENT_RECAP_MAX_CHARS = 10_000;
export const RESOURCE_URL_MAX_LENGTH = 2048;
export const LIFT_SUPPRESSION_REASON_MIN = 3;
export const LIFT_SUPPRESSION_REASON_MAX = 500;
export const INTAKE_MAX_ACTIVE_QUESTIONS = 10;
export const INTAKE_LABEL_MAX_CHARS = 200;
export const INTAKE_HELP_TEXT_MAX_CHARS = 300;
export const INTAKE_OPTIONS_MIN = 2;
export const INTAKE_OPTIONS_MAX = 20;
export const INTAKE_OPTION_MAX_CHARS = 120;
export const INTAKE_SHORT_TEXT_MAX_CHARS = 500;

export function validateOptionalHttpsUrl(
  value: string,
  label = 'URL',
  maxLength = RESOURCE_URL_MAX_LENGTH,
): string | null {
  if (value.includes('\0')) return `${label} contains an invalid character.`;
  const trimmed = value.trim();
  if (!trimmed) return null;
  if (countChars(trimmed) > maxLength) {
    return `${label} must be no more than ${maxLength} characters.`;
  }
  if (/\s/.test(trimmed) || !/^https:\/\//i.test(trimmed)) {
    return `${label} must be a valid URL starting with https://.`;
  }
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== 'https:' || !parsed.hostname) {
      return `${label} must be a valid URL starting with https://.`;
    }
    return null;
  } catch {
    return `${label} must be a valid https:// URL.`;
  }
}

export function validateEventRecapMarkdown(value: string): string | null {
  if (value.includes('\0')) return 'Recap contains an invalid character.';
  const trimmed = value.trim();
  if (countChars(trimmed) > EVENT_RECAP_MAX_CHARS) {
    return `Event recap must be no more than ${EVENT_RECAP_MAX_CHARS.toLocaleString()} characters.`;
  }
  return null;
}

export function validateLiftSuppressionReason(value: string): string | null {
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) {
      return 'Reason must be a single line without control characters.';
    }
  }
  const len = countChars(value.trim());
  if (len < LIFT_SUPPRESSION_REASON_MIN || len > LIFT_SUPPRESSION_REASON_MAX) {
    return `Reason must be between ${LIFT_SUPPRESSION_REASON_MIN} and ${LIFT_SUPPRESSION_REASON_MAX} characters.`;
  }
  return null;
}

export const TOPIC_TAG_MIN_LEN = 2;
export const TOPIC_TAG_MAX_LEN = 50;

export function normalizeTopicTagClient(
  raw: string,
): { ok: true; value: string | null } | { ok: false; error: string } {
  for (let i = 0; i < raw.length; i += 1) {
    const code = raw.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) {
      return { ok: false, error: 'Tags must not contain line breaks or control characters.' };
    }
  }
  const trimmed = raw.trim();
  if (!trimmed) return { ok: true, value: null };

  let slug = '';
  let prevHyphen = false;
  for (const ch of trimmed) {
    if (ch === ' ' || ch === '_' || ch === '-') {
      if (slug.length === 0) {
        return { ok: false, error: 'Tags must start and end with a letter or number.' };
      }
      if (!prevHyphen) {
        slug += '-';
        prevHyphen = true;
      }
    } else if (/^[a-zA-Z0-9]$/.test(ch)) {
      slug += ch.toLowerCase();
      prevHyphen = false;
    } else {
      return {
        ok: false,
        error: 'Tags may only contain ASCII letters, numbers, spaces, underscores, or hyphens.',
      };
    }
  }

  if (prevHyphen || slug.length === 0) {
    return { ok: false, error: 'Tags must start and end with a letter or number.' };
  }
  if (slug.length < TOPIC_TAG_MIN_LEN || slug.length > TOPIC_TAG_MAX_LEN) {
    return { ok: false, error: 'Each tag must be between 2 and 50 characters.' };
  }
  return { ok: true, value: slug };
}

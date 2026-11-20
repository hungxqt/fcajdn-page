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
  if (!trimmed) return 'Vui lòng nhập email.';
  if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(trimmed)) {
    return 'Email không đúng định dạng.';
  }
  return null;
}

export function validatePassword(password: string): string | null {
  if (!password) return 'Vui lòng nhập mật khẩu.';
  if (password.length < 12) return 'Mật khẩu cần tối thiểu 12 ký tự.';
  if (password.length > 128) return 'Mật khẩu tối đa 128 ký tự.';
  return null;
}

export function validateName(name: string): string | null {
  const trimmed = name.trim();
  if (trimmed.length < 2) return 'Họ tên cần tối thiểu 2 ký tự.';
  if (trimmed.length > 100) return 'Họ tên tối đa 100 ký tự.';
  return null;
}

export function parseTagsInput(raw: string): { tags: string[]; error: string | null } {
  const parts = raw
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean);
  const unique = Array.from(new Set(parts));
  if (unique.length > 10) {
    return { tags: unique, error: 'Tối đa 10 thẻ (tags).' };
  }
  for (const tag of unique) {
    if (tag.length < 2 || tag.length > 50) {
      return { tags: unique, error: `Thẻ "${tag}" phải có từ 2 đến 50 ký tự.` };
    }
  }
  return { tags: unique, error: null };
}

export function validateSlideFile(file: File): string | null {
  if (file.size <= 0) {
    return 'Tệp không hợp lệ (dung lượng 0 bytes).';
  }
  if (file.size > MAX_SLIDE_SIZE_BYTES) {
    return 'Tệp vượt quá giới hạn dung lượng 25 MB.';
  }
  const lowerName = file.name.toLowerCase();
  const hasAllowedExtension = ALLOWED_SLIDE_EXTENSIONS.some((ext) => lowerName.endsWith(ext));
  if (!hasAllowedExtension) {
    return 'Chỉ chấp nhận tệp .pdf hoặc .pptx.';
  }
  if (file.type && !ALLOWED_SLIDE_MIME_TYPES.has(file.type)) {
    // Allow empty or generic octet-stream when browser cannot infer .pptx MIME reliably.
    if (file.type !== 'application/octet-stream') {
      return 'Định dạng MIME của tệp không được hỗ trợ (.pdf hoặc .pptx).';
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
  if (reason.includes('\0')) {
    return 'Lý do tham gia chứa ký tự không hợp lệ.';
  }
  const trimmed = reason.trim();
  const length = countChars(trimmed);
  if (length === 0) {
    return 'Vui lòng nhập lý do tham gia sự kiện.';
  }
  if (length < REGISTRATION_REASON_MIN) {
    return `Lý do tham gia cần tối thiểu ${REGISTRATION_REASON_MIN} ký tự.`;
  }
  if (length > REGISTRATION_REASON_MAX) {
    return `Lý do tham gia tối đa ${REGISTRATION_REASON_MAX} ký tự.`;
  }
  return null;
}

export function validateReviewNote(note: string, required: boolean): string | null {
  if (note.includes('\0')) {
    return 'Ghi chú xét duyệt chứa ký tự không hợp lệ.';
  }
  const trimmed = note.trim();
  const length = countChars(trimmed);
  if (required && length === 0) {
    return `Vui lòng nhập lý do từ chối (tối đa ${REVIEW_NOTE_MAX} ký tự).`;
  }
  if (length > REVIEW_NOTE_MAX) {
    return `Ghi chú xét duyệt tối đa ${REVIEW_NOTE_MAX} ký tự.`;
  }
  return null;
}

export const HEADLINE_MAX_LENGTH = 160;
export const SPEAKER_BIO_MAX_LENGTH = 2000;
export const PROFILE_URL_MAX_LENGTH = 512;

export function validateHeadline(value: string): string | null {
  if (value.includes('\0')) {
    return 'Tiêu đề giới thiệu chứa ký tự không hợp lệ.';
  }
  const trimmed = value.trim();
  if (trimmed && countChars(trimmed) > HEADLINE_MAX_LENGTH) {
    return `Tiêu đề giới thiệu tối đa ${HEADLINE_MAX_LENGTH} ký tự.`;
  }
  return null;
}

export function validateSpeakerBio(value: string): string | null {
  if (value.includes('\0')) {
    return 'Tiểu sử diễn giả chứa ký tự không hợp lệ.';
  }
  const trimmed = value.trim();
  if (trimmed && countChars(trimmed) > SPEAKER_BIO_MAX_LENGTH) {
    return `Tiểu sử diễn giả tối đa ${SPEAKER_BIO_MAX_LENGTH} ký tự.`;
  }
  return null;
}

/**
 * Validates an optional external profile URL requiring strict `https://` scheme and max length 512.
 * Empty / whitespace-only input is considered cleared (valid).
 */
export function validateHttpsProfileUrl(value: string, label = 'Liên kết'): string | null {
  if (value.includes('\0')) {
    return `${label} chứa ký tự không hợp lệ.`;
  }
  const trimmed = value.trim();
  if (!trimmed) return null;
  if (countChars(trimmed) > PROFILE_URL_MAX_LENGTH) {
    return `${label} tối đa ${PROFILE_URL_MAX_LENGTH} ký tự.`;
  }
  if (/\s/.test(trimmed) || !/^https:\/\//i.test(trimmed)) {
    return `${label} phải là URL hợp lệ bắt đầu bằng https://.`;
  }
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== 'https:' || !parsed.hostname) {
      return `${label} phải là URL hợp lệ bắt đầu bằng https://.`;
    }
    return null;
  } catch {
    return `${label} không đúng định dạng URL https://.`;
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

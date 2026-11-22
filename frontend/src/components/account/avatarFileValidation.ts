import { getCurrentLocale, translate } from '../../i18n/localeStore';

export const MAX_AVATAR_SIZE_BYTES = 2 * 1024 * 1024; // 2 MiB
export const ALLOWED_AVATAR_MIME_TYPES = new Set(['image/jpeg', 'image/png', 'image/webp']);
export const ALLOWED_AVATAR_EXTENSIONS = ['.jpg', '.jpeg', '.png', '.webp'];
export const MAX_RECONCILE_LOOPS = 2;

export type EditorPhase =
  | 'idle'
  | 'uploading'
  | 'processing'
  | 'reconciling'
  | 'cancelling'
  | 'removing'
  | 'needs_reconciliation'
  | 'conflict_412';

/** Validates avatar candidate file size, MIME type, and fallback filename extension. */
export function validateAvatarFile(file: File): string | null {
  const locale = getCurrentLocale();
  if (file.size <= 0) {
    return translate(locale, 'me.avatar.validationEmpty');
  }
  if (file.size > MAX_AVATAR_SIZE_BYTES) {
    return translate(locale, 'me.avatar.validationTooLarge');
  }
  if (file.type) {
    if (!ALLOWED_AVATAR_MIME_TYPES.has(file.type.toLowerCase())) {
      return translate(locale, 'me.avatar.validationFormat');
    }
    return null;
  }
  const lower = file.name.toLowerCase();
  if (!ALLOWED_AVATAR_EXTENSIONS.some((ext) => lower.endsWith(ext))) {
    return translate(locale, 'me.avatar.validationFormat');
  }
  return null;
}

/** Creates an object URL preview when running in a browser with URL.createObjectURL. */
export function safeCreatePreviewUrl(file: File): string | null {
  if (typeof URL === 'undefined' || typeof URL.createObjectURL !== 'function') {
    return null;
  }
  try {
    return URL.createObjectURL(file);
  } catch {
    return null;
  }
}

/** Safely revokes a previously allocated blob preview URL. */
export function safeRevokePreviewUrl(url: string | null): void {
  if (!url) return;
  if (typeof URL !== 'undefined' && typeof URL.revokeObjectURL === 'function') {
    try {
      URL.revokeObjectURL(url);
    } catch {
      // Ignore cleanup errors.
    }
  }
}

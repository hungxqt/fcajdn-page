/**
 * Per-user, per-event draft of the attendee registration form (reason and intake answers), kept
 * in `sessionStorage` while the applicant leaves to complete the profile, and cleared once the
 * application is submitted. Only this tab sees it; nothing is sent anywhere.
 *
 * The key holds the user id, so another account signed in on the same tab never reads it, and
 * every draft is removed when the session ends (`clearAllRegistrationDrafts`, called by AuthContext).
 */
export type RegistrationAnswerDraft = string | string[] | boolean;

export interface RegistrationDraft {
  reason: string;
  answers: Record<string, RegistrationAnswerDraft>;
  self_reported_source?: string;
}

const KEY_PREFIX = 'fcaj:registration-draft:';
/** Generous cap so a corrupted or hostile value cannot grow the form without bound. */
const MAX_DRAFT_CHARS = 20_000;

function storageKey(userId: string, eventId: string): string {
  return `${KEY_PREFIX}${encodeURIComponent(userId)}:${encodeURIComponent(eventId)}`;
}

function draftKeys(): string[] {
  const keys: string[] = [];
  for (let i = 0; i < window.sessionStorage.length; i += 1) {
    const key = window.sessionStorage.key(i);
    if (key?.startsWith(KEY_PREFIX)) keys.push(key);
  }
  return keys;
}

/** Remove drafts that belong to someone else or have no owner (the pre-owner key format). */
function dropForeignDrafts(userId: string): void {
  const ownPrefix = `${KEY_PREFIX}${encodeURIComponent(userId)}:`;
  for (const key of draftKeys()) {
    if (!key.startsWith(ownPrefix)) window.sessionStorage.removeItem(key);
  }
}

function isAnswer(value: unknown): value is RegistrationAnswerDraft {
  return (
    typeof value === 'string' ||
    typeof value === 'boolean' ||
    (Array.isArray(value) && value.every((item) => typeof item === 'string'))
  );
}

export function loadRegistrationDraft(userId: string, eventId: string): RegistrationDraft | null {
  if (!userId || !eventId) return null;
  try {
    dropForeignDrafts(userId);
    const raw = window.sessionStorage.getItem(storageKey(userId, eventId));
    if (!raw || raw.length > MAX_DRAFT_CHARS) return null;
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object') return null;
    const { reason, answers, self_reported_source } = parsed as {
      reason?: unknown;
      answers?: unknown;
      self_reported_source?: unknown;
    };
    const safeAnswers: Record<string, RegistrationAnswerDraft> = {};
    if (answers && typeof answers === 'object' && !Array.isArray(answers)) {
      for (const [id, value] of Object.entries(answers)) {
        if (isAnswer(value)) safeAnswers[id] = value;
      }
    }
    return {
      reason: typeof reason === 'string' ? reason : '',
      answers: safeAnswers,
      ...(typeof self_reported_source === 'string' && self_reported_source
        ? { self_reported_source }
        : {}),
    };
  } catch {
    return null;
  }
}

export function saveRegistrationDraft(userId: string, eventId: string, draft: RegistrationDraft): void {
  if (!userId || !eventId) return;
  try {
    const key = storageKey(userId, eventId);
    const empty =
      !draft.reason.trim() &&
      Object.keys(draft.answers).length === 0 &&
      !draft.self_reported_source;
    if (empty) {
      window.sessionStorage.removeItem(key);
      return;
    }
    const raw = JSON.stringify(draft);
    if (raw.length <= MAX_DRAFT_CHARS) window.sessionStorage.setItem(key, raw);
  } catch {
    // Storage may be full or unavailable; the form still works without a draft.
  }
}

export function clearRegistrationDraft(userId: string, eventId: string): void {
  try {
    window.sessionStorage.removeItem(storageKey(userId, eventId));
  } catch {
    // Storage may be unavailable.
  }
}

/** Remove every registration draft of every account (sign-out or a session for another user). */
export function clearAllRegistrationDrafts(): void {
  try {
    for (const key of draftKeys()) window.sessionStorage.removeItem(key);
  } catch {
    // Storage may be unavailable.
  }
}

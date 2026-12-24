/**
 * Per-user, per-event draft of the attendee registration form (reason and intake answers), kept
 * in `sessionStorage` while the applicant leaves to complete the profile, and cleared once the
 * application is submitted. Only this tab sees it; nothing is sent anywhere.
 *
 * The key holds the user id, so another account on the same tab never reads it, and a switch
 * back to the owner finds it again (ADR-multi-account 3.9.6). Drafts of users who are no longer
 * signed in on this browser are removed by `pruneRegistrationDrafts` after each bootstrap, and a
 * sign-out removes the signed-out user's drafts (`clearRegistrationDraftsForUser`).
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

/** The owner encoded in a draft key, or `null` for the pre-owner format `<prefix><eventId>`. */
function draftOwner(key: string): string | null {
  const rest = key.slice(KEY_PREFIX.length);
  const separator = rest.indexOf(':');
  if (separator < 0) return null;
  try {
    return decodeURIComponent(rest.slice(0, separator));
  } catch {
    return null;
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

/**
 * Keeps only the drafts of users still signed in on this browser; drafts without an owner
 * (the pre-owner key format) are removed too.
 */
export function pruneRegistrationDrafts(signedInUserIds: string[]): void {
  const keep = new Set(signedInUserIds);
  try {
    for (const key of draftKeys()) {
      const owner = draftOwner(key);
      if (owner === null || !keep.has(owner)) window.sessionStorage.removeItem(key);
    }
  } catch {
    // Storage may be unavailable.
  }
}

/** Removes every draft of one user (that user signed out of this browser). */
export function clearRegistrationDraftsForUser(userId: string): void {
  if (!userId) return;
  try {
    for (const key of draftKeys()) {
      if (draftOwner(key) === userId) window.sessionStorage.removeItem(key);
    }
  } catch {
    // Storage may be unavailable.
  }
}

/** Remove every registration draft of every account. */
export function clearAllRegistrationDrafts(): void {
  try {
    for (const key of draftKeys()) window.sessionStorage.removeItem(key);
  } catch {
    // Storage may be unavailable.
  }
}

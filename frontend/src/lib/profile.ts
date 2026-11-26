import { ApiError } from './api';

export function profileRedirectPath(next: string): string {
  return `/settings/notifications?incomplete=1&next=${encodeURIComponent(next)}#profile-details`;
}

export function isProfileIncompleteError(error: unknown): error is ApiError {
  return error instanceof ApiError && error.code === 'profile_incomplete';
}

const MISSING_FIELD_LABELS: Record<string, string> = {
  occupation_status: 'Current status',
  cloud_experience_band: 'Cloud experience',
  linkedin_url: 'LinkedIn link',
  facebook_url: 'Facebook link',
  school_name: 'School',
  job_title: 'Job title',
};

/** Human-readable names of profile field codes (`missing_fields` of the API or of `user.profile`). */
export function missingProfileLabels(fields: readonly string[]): string[] {
  return fields.map((field) => MISSING_FIELD_LABELS[field] ?? field);
}

/** Human-readable names of the profile items listed in `errors.missing_fields` of a `profile_incomplete` error. */
export function missingProfileItems(error: ApiError): string[] {
  const raw = error.errors?.missing_fields;
  if (!Array.isArray(raw)) return [];
  return missingProfileLabels(raw.filter((field): field is string => typeof field === 'string'));
}

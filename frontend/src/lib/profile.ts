import { ApiError } from './api';

export function profileRedirectPath(next: string): string {
  return `/settings/notifications?incomplete=1&next=${encodeURIComponent(next)}#profile-details`;
}

export function isProfileIncompleteError(error: unknown): error is ApiError {
  return error instanceof ApiError && error.code === 'profile_incomplete';
}

import { ApiError } from './api';

export function profileRedirectPath(next: string): string {
  return `/me/profile?incomplete=1&next=${encodeURIComponent(next)}`;
}

export function isProfileIncompleteError(error: unknown): error is ApiError {
  return error instanceof ApiError && error.code === 'profile_incomplete';
}

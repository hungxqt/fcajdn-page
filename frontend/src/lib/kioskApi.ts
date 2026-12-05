import { apiFetch } from './api';
import type {
  BadgeLayout,
  BadgeRoleKind,
  BadgeRosterResponse,
  KioskConfigView,
  KioskLockResponse,
  KioskLookupResponse,
  UnlockKioskRequest,
  UpsertKioskConfigRequest,
} from '../types/api';

export function getKioskConfig(eventId: string, signal?: AbortSignal): Promise<KioskConfigView> {
  return apiFetch<KioskConfigView>(`/api/v1/admin/events/${encodeURIComponent(eventId)}/kiosk/config`, {
    signal,
  });
}

export function upsertKioskConfig(
  eventId: string,
  payload: UpsertKioskConfigRequest,
): Promise<KioskConfigView> {
  return apiFetch<KioskConfigView>(`/api/v1/admin/events/${encodeURIComponent(eventId)}/kiosk/config`, {
    method: 'PUT',
    body: payload,
  });
}

export function lockKioskSession(eventId: string): Promise<KioskLockResponse> {
  return apiFetch<KioskLockResponse>(`/api/v1/admin/events/${encodeURIComponent(eventId)}/kiosk/lock`, {
    method: 'POST',
    retryOnTransient: false,
  });
}

export function unlockKioskSession(
  eventId: string,
  payload: UnlockKioskRequest,
): Promise<{ unlocked: boolean }> {
  return apiFetch<{ unlocked: boolean }>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/kiosk/unlock`,
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
      skipAuthRedirect: true,
    },
  );
}

export function lookupKioskGuests(
  eventId: string,
  q: string,
  signal?: AbortSignal,
): Promise<KioskLookupResponse> {
  const qs = new URLSearchParams({ q }).toString();
  return apiFetch<KioskLookupResponse>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/kiosk/lookup?${qs}`,
    { signal },
  );
}

export interface ListBadgesParams {
  role?: BadgeRoleKind | '';
  checked_in?: boolean | null;
  include_secondary?: boolean;
  layout?: BadgeLayout;
  page?: number;
  page_size?: number;
}

export function listEventBadges(
  eventId: string,
  params: ListBadgesParams = {},
  signal?: AbortSignal,
): Promise<BadgeRosterResponse> {
  const qs = new URLSearchParams();
  if (params.role) qs.set('role', params.role);
  if (typeof params.checked_in === 'boolean') qs.set('checked_in', String(params.checked_in));
  if (typeof params.include_secondary === 'boolean') {
    qs.set('include_secondary', String(params.include_secondary));
  }
  if (params.layout) qs.set('layout', params.layout);
  if (typeof params.page === 'number') qs.set('page', String(params.page));
  if (typeof params.page_size === 'number') qs.set('page_size', String(params.page_size));
  const suffix = qs.toString() ? `?${qs.toString()}` : '';
  return apiFetch<BadgeRosterResponse>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/badges${suffix}`,
    { signal },
  );
}

export function getSingleEventBadge(
  eventId: string,
  target: string | { participationId?: string | null; checkInId?: string | null },
  layout?: BadgeLayout,
  signal?: AbortSignal,
): Promise<BadgeRosterResponse> {
  const qs = new URLSearchParams();
  if (typeof target === 'string') {
    qs.set('participation_id', target);
  } else if (target.participationId) {
    qs.set('participation_id', target.participationId);
  } else if (target.checkInId) {
    qs.set('check_in_id', target.checkInId);
  }
  if (layout) qs.set('layout', layout);
  return apiFetch<BadgeRosterResponse>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/badges?${qs.toString()}`,
    { signal },
  );
}

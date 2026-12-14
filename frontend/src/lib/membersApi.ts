import { apiFetch } from './api';
import type {
  MemberActivityTab,
  MemberProfileActivityPageView,
  MemberProfileSettingsView,
  MemberProfileView,
  UpdateMemberProfileParams,
} from '../types/api';

const SAFE_MEMBER_AVATAR_URL_RE =
  /^\/api\/v1\/(?:members|speakers)\/[0-9a-f-]{36}\/avatar\/[0-9a-f-]{36}$/i;

export function toSafeMemberAvatarUrl(raw: string | null | undefined): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  return SAFE_MEMBER_AVATAR_URL_RE.test(trimmed) ? trimmed : null;
}

export function getPublicMemberProfile(
  memberId: string,
  options?: { signal?: AbortSignal },
): Promise<MemberProfileView> {
  return apiFetch<MemberProfileView>(`/api/v1/members/${encodeURIComponent(memberId)}`, {
    signal: options?.signal,
  });
}

export function getPublicMemberActivity(
  memberId: string,
  params: {
    tab: MemberActivityTab;
    page?: number;
    page_size?: number;
  },
  options?: { signal?: AbortSignal },
): Promise<MemberProfileActivityPageView> {
  return apiFetch<MemberProfileActivityPageView>(
    `/api/v1/members/${encodeURIComponent(memberId)}/activity`,
    {
      query: {
        tab: params.tab,
        page: params.page,
        page_size: params.page_size,
      },
      signal: options?.signal,
    },
  );
}

export function getMyMemberProfile(options?: {
  signal?: AbortSignal;
}): Promise<MemberProfileSettingsView> {
  return apiFetch<MemberProfileSettingsView>('/api/v1/me/member-profile', {
    signal: options?.signal,
  });
}

export function updateMyMemberProfile(
  payload: UpdateMemberProfileParams,
  options?: { signal?: AbortSignal },
): Promise<MemberProfileSettingsView> {
  return apiFetch<MemberProfileSettingsView>('/api/v1/me/member-profile', {
    method: 'PATCH',
    body: payload,
    signal: options?.signal,
  });
}

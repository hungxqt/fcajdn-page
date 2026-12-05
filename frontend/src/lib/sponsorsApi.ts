import { apiFetch, uploadMultipartFormData } from './api';
import type {
  AdminEventSponsorView,
  AdminEventSponsorsListResponse,
  AdminSponsorView,
  AttachEventSponsorRequest,
  CommunityPartnerView,
  CommunityPartnersListResponse,
  CreateSponsorRequest,
  EventSponsorPublicView,
  EventSponsorsListResponse,
  ListResponse,
  ReorderEventSponsorsRequest,
  UpdateEventSponsorRequest,
  UpdateSponsorRequest,
} from '../types/api';

export interface ListAdminSponsorsParams {
  q?: string;
  status?: 'all' | 'active' | 'archived';
  community_partner?: boolean;
  page?: number;
  page_size?: number;
}

export function listCommunityPartners(
  signal?: AbortSignal,
): Promise<CommunityPartnerView[]> {
  return apiFetch<CommunityPartnersListResponse>('/api/v1/community-partners', {
    signal,
  }).then((res) => (Array.isArray(res?.data) ? res.data : []));
}

export function listEventSponsors(
  eventId: string,
  signal?: AbortSignal,
): Promise<EventSponsorPublicView[]> {
  return apiFetch<EventSponsorsListResponse>(
    `/api/v1/events/${encodeURIComponent(eventId)}/sponsors`,
    { signal },
  ).then((res) => (Array.isArray(res?.data) ? res.data : []));
}

export function listAdminSponsors(
  params: ListAdminSponsorsParams = {},
  signal?: AbortSignal,
): Promise<ListResponse<AdminSponsorView>> {
  const query: Record<string, string | number | boolean | undefined> = {
    page: params.page,
    page_size: params.page_size,
  };
  if (params.q && params.q.trim()) {
    query.q = params.q.trim();
  }
  if (params.status) {
    query.status = params.status;
  }
  if (typeof params.community_partner === 'boolean') {
    query.community_partner = params.community_partner;
  }
  return apiFetch<ListResponse<AdminSponsorView>>('/api/v1/admin/sponsors', {
    query,
    signal,
  });
}

export function getAdminSponsor(
  sponsorId: string,
  signal?: AbortSignal,
): Promise<AdminSponsorView> {
  return apiFetch<AdminSponsorView>(
    `/api/v1/admin/sponsors/${encodeURIComponent(sponsorId)}`,
    { signal },
  );
}

export function createAdminSponsor(
  payload: CreateSponsorRequest,
): Promise<AdminSponsorView> {
  return apiFetch<AdminSponsorView>('/api/v1/admin/sponsors', {
    method: 'POST',
    body: payload,
  });
}

export function updateAdminSponsor(
  sponsorId: string,
  payload: UpdateSponsorRequest,
): Promise<AdminSponsorView> {
  return apiFetch<AdminSponsorView>(
    `/api/v1/admin/sponsors/${encodeURIComponent(sponsorId)}`,
    {
      method: 'PATCH',
      body: payload,
    },
  );
}

export function uploadSponsorLogo(options: {
  sponsorId: string;
  logoVersion: number;
  file: File;
  signal?: AbortSignal;
}): Promise<AdminSponsorView> {
  const formData = new FormData();
  formData.append('file', options.file);
  return uploadMultipartFormData<AdminSponsorView>({
    path: `/api/v1/admin/sponsors/${encodeURIComponent(options.sponsorId)}/logo`,
    method: 'PUT',
    formData,
    headers: {
      'If-Match': `"v${options.logoVersion}"`,
    },
    payloadTooLargeCode: 'sponsor_logo_payload_too_large',
    networkErrorDescription:
      'Could not connect to the server while uploading the sponsor logo. Try again.',
    signal: options.signal,
  });
}

export function deleteSponsorLogo(
  sponsorId: string,
  logoVersion: number,
): Promise<AdminSponsorView> {
  return apiFetch<AdminSponsorView>(
    `/api/v1/admin/sponsors/${encodeURIComponent(sponsorId)}/logo`,
    {
      method: 'DELETE',
      headers: {
        'If-Match': `"v${logoVersion}"`,
      },
    },
  );
}

export function listAdminEventSponsors(
  eventId: string,
  signal?: AbortSignal,
): Promise<AdminEventSponsorView[]> {
  return apiFetch<AdminEventSponsorsListResponse>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/sponsors`,
    { signal },
  ).then((res) => (Array.isArray(res?.data) ? res.data : []));
}

export function attachAdminEventSponsor(
  eventId: string,
  payload: AttachEventSponsorRequest,
): Promise<AdminEventSponsorView> {
  return apiFetch<AdminEventSponsorView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/sponsors`,
    {
      method: 'POST',
      body: payload,
    },
  );
}

export function updateAdminEventSponsor(
  eventId: string,
  attachmentId: string,
  payload: UpdateEventSponsorRequest,
): Promise<AdminEventSponsorView> {
  return apiFetch<AdminEventSponsorView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/sponsors/${encodeURIComponent(attachmentId)}`,
    {
      method: 'PATCH',
      body: payload,
    },
  );
}

export function reorderAdminEventSponsors(
  eventId: string,
  payload: ReorderEventSponsorsRequest,
): Promise<AdminEventSponsorView[]> {
  return apiFetch<AdminEventSponsorsListResponse>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/sponsors/order`,
    {
      method: 'PUT',
      body: payload,
    },
  ).then((res) => (Array.isArray(res?.data) ? res.data : []));
}

export function detachAdminEventSponsor(
  eventId: string,
  attachmentId: string,
): Promise<void> {
  return apiFetch<void>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/sponsors/${encodeURIComponent(attachmentId)}`,
    {
      method: 'DELETE',
    },
  );
}

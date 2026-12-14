import { apiFetch } from './api';
import type {
  AdminVolunteerAssignmentView,
  AdminVolunteerRoleView,
  AdminVolunteerRolesListResponse,
  ApplyVolunteerRequest,
  BatchCompleteVolunteerAssignmentsRequest,
  BatchVolunteerCompletionResponse,
  CompleteVolunteerAssignmentRequest,
  CreateVolunteerRoleRequest,
  ListResponse,
  MyVolunteerAssignmentView,
  PublicVolunteerRolesResponse,
  ReviewVolunteerAssignmentRequest,
  UpdateVolunteerRoleRequest,
  VolunteerAssignmentStatus,
  VolunteerAssignmentView,
} from '../types/api';

export function getPublicEventVolunteerRoles(
  eventId: string,
  signal?: AbortSignal,
): Promise<PublicVolunteerRolesResponse> {
  return apiFetch<PublicVolunteerRolesResponse>(
    `/api/v1/events/${encodeURIComponent(eventId)}/volunteer-roles`,
    { signal },
  );
}

export function applyForVolunteerRole(
  eventId: string,
  payload: ApplyVolunteerRequest,
): Promise<VolunteerAssignmentView> {
  return apiFetch<VolunteerAssignmentView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/volunteer-applications`,
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function withdrawMyVolunteerAssignment(
  eventId: string,
): Promise<VolunteerAssignmentView> {
  return apiFetch<VolunteerAssignmentView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/volunteer-assignments/me`,
    {
      method: 'DELETE',
      retryOnTransient: false,
    },
  );
}

export function listMyVolunteerAssignments(params?: {
  page?: number;
  page_size?: number;
  signal?: AbortSignal;
}): Promise<ListResponse<MyVolunteerAssignmentView>> {
  return apiFetch<ListResponse<MyVolunteerAssignmentView>>(
    '/api/v1/me/volunteer-assignments',
    {
      query: {
        page: params?.page,
        page_size: params?.page_size,
      },
      signal: params?.signal,
    },
  );
}

export function listAdminEventVolunteerRoles(
  eventId: string,
  signal?: AbortSignal,
): Promise<AdminVolunteerRolesListResponse> {
  return apiFetch<AdminVolunteerRolesListResponse>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/volunteer-roles`,
    { signal },
  );
}

export function createAdminEventVolunteerRole(
  eventId: string,
  payload: CreateVolunteerRoleRequest,
): Promise<AdminVolunteerRoleView> {
  return apiFetch<AdminVolunteerRoleView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/volunteer-roles`,
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function updateAdminEventVolunteerRole(
  eventId: string,
  roleId: string,
  payload: UpdateVolunteerRoleRequest,
): Promise<AdminVolunteerRoleView> {
  return apiFetch<AdminVolunteerRoleView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/volunteer-roles/${encodeURIComponent(roleId)}`,
    {
      method: 'PATCH',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function archiveAdminEventVolunteerRole(
  eventId: string,
  roleId: string,
): Promise<void> {
  return apiFetch<void>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/volunteer-roles/${encodeURIComponent(roleId)}`,
    {
      method: 'DELETE',
      retryOnTransient: false,
    },
  );
}

export function listAdminEventVolunteerAssignments(
  eventId: string,
  params?: {
    status?: VolunteerAssignmentStatus | '';
    role_id?: string;
    page?: number;
    page_size?: number;
    signal?: AbortSignal;
  },
): Promise<ListResponse<AdminVolunteerAssignmentView>> {
  return apiFetch<ListResponse<AdminVolunteerAssignmentView>>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/volunteer-assignments`,
    {
      query: {
        status: params?.status || undefined,
        role_id: params?.role_id || undefined,
        page: params?.page,
        page_size: params?.page_size,
      },
      signal: params?.signal,
    },
  );
}

export function reviewAdminVolunteerAssignment(
  eventId: string,
  assignmentId: string,
  payload: ReviewVolunteerAssignmentRequest,
): Promise<AdminVolunteerAssignmentView> {
  return apiFetch<AdminVolunteerAssignmentView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/volunteer-assignments/${encodeURIComponent(assignmentId)}/review`,
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function completeAdminVolunteerAssignment(
  eventId: string,
  assignmentId: string,
  payload: CompleteVolunteerAssignmentRequest = {},
): Promise<AdminVolunteerAssignmentView> {
  return apiFetch<AdminVolunteerAssignmentView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/volunteer-assignments/${encodeURIComponent(assignmentId)}/complete`,
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function batchCompleteAdminVolunteerAssignments(
  eventId: string,
  payload: BatchCompleteVolunteerAssignmentsRequest,
): Promise<BatchVolunteerCompletionResponse> {
  return apiFetch<BatchVolunteerCompletionResponse>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/volunteer-assignments/batch-complete`,
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
    },
  );
}

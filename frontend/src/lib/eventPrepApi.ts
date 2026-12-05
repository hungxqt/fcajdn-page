import { apiFetch } from './api';
import type {
  ApplyPrepTemplateRequest,
  ArchivePrepTemplateRequest,
  CreatePrepTaskRequest,
  CreatePrepTemplateRequest,
  EventPrepChecklistResponse,
  PrepTaskView,
  PrepTemplateDetailView,
  PrepTemplateListResponse,
  ReorderPrepTasksRequest,
  UpdatePrepTaskRequest,
  UpdatePrepTemplateRequest,
} from '../types/api';

export function listPrepTemplates(params?: {
  include_archived?: boolean;
  signal?: AbortSignal;
}): Promise<PrepTemplateListResponse> {
  const qs = new URLSearchParams();
  if (params?.include_archived) {
    qs.set('include_archived', 'true');
  }
  const query = qs.toString();
  return apiFetch<PrepTemplateListResponse>(
    query ? `/api/v1/admin/prep-templates?${query}` : '/api/v1/admin/prep-templates',
    { signal: params?.signal },
  );
}

export function getPrepTemplate(
  templateId: string,
  signal?: AbortSignal,
): Promise<PrepTemplateDetailView> {
  return apiFetch<PrepTemplateDetailView>(
    `/api/v1/admin/prep-templates/${encodeURIComponent(templateId)}`,
    { signal },
  );
}

export function createPrepTemplate(
  payload: CreatePrepTemplateRequest,
): Promise<PrepTemplateDetailView> {
  return apiFetch<PrepTemplateDetailView>('/api/v1/admin/prep-templates', {
    method: 'POST',
    body: payload,
    retryOnTransient: false,
  });
}

export function updatePrepTemplate(
  templateId: string,
  payload: UpdatePrepTemplateRequest,
): Promise<PrepTemplateDetailView> {
  return apiFetch<PrepTemplateDetailView>(
    `/api/v1/admin/prep-templates/${encodeURIComponent(templateId)}`,
    {
      method: 'PUT',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function archivePrepTemplate(
  templateId: string,
  payload: ArchivePrepTemplateRequest,
): Promise<PrepTemplateDetailView> {
  return apiFetch<PrepTemplateDetailView>(
    `/api/v1/admin/prep-templates/${encodeURIComponent(templateId)}/archive`,
    {
      method: 'PATCH',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function getAdminEventPrepChecklist(
  eventId: string,
  signal?: AbortSignal,
): Promise<EventPrepChecklistResponse> {
  return apiFetch<EventPrepChecklistResponse>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/prep-tasks`,
    { signal },
  );
}

export function applyAdminEventPrepTemplate(
  eventId: string,
  payload: ApplyPrepTemplateRequest,
): Promise<EventPrepChecklistResponse> {
  return apiFetch<EventPrepChecklistResponse>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/prep-tasks/apply-template`,
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function createAdminEventPrepTask(
  eventId: string,
  payload: CreatePrepTaskRequest,
): Promise<PrepTaskView> {
  return apiFetch<PrepTaskView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/prep-tasks`,
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function updateAdminEventPrepTask(
  eventId: string,
  taskId: string,
  payload: UpdatePrepTaskRequest,
): Promise<PrepTaskView> {
  return apiFetch<PrepTaskView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/prep-tasks/${encodeURIComponent(taskId)}`,
    {
      method: 'PATCH',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function reorderAdminEventPrepTasks(
  eventId: string,
  payload: ReorderPrepTasksRequest,
): Promise<EventPrepChecklistResponse> {
  return apiFetch<EventPrepChecklistResponse>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/prep-tasks/order`,
    {
      method: 'PUT',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function deleteAdminEventPrepTask(eventId: string, taskId: string): Promise<void> {
  return apiFetch<void>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/prep-tasks/${encodeURIComponent(taskId)}`,
    {
      method: 'DELETE',
      retryOnTransient: false,
    },
  );
}

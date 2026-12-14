import { apiFetch } from './api';
import type {
  AdminCuratedResourceView,
  AdminResourceReportView,
  CreateCuratedResourceRequest,
  CreateResourceReportRequest,
  ListResponse,
  ResolveResourceReportRequest,
  ResourceFacetsView,
  ResourceHealthStatus,
  ResourceKind,
  ResourceLibraryItemView,
  ResourceReportReceiptView,
  ResourceReportStatus,
  ResourceSourceKind,
  ResourceStatus,
  ResourceTrackResponseView,
  SubmissionDownloadUrlResponse,
  UpdateCuratedResourceRequest,
} from '../types/api';

export type ResourceSortOption = 'featured' | 'recent' | 'popular';

export interface ListPublicResourcesParams {
  q?: string;
  kind?: ResourceKind | ResourceSourceKind;
  tag?: string;
  event_id?: string;
  series_id?: string;
  featured?: boolean;
  sort?: ResourceSortOption;
  page?: number;
  per_page?: number;
}

export interface ListAdminResourcesParams {
  event_id?: string;
  status?: ResourceStatus | 'all';
  health_status?: ResourceHealthStatus | 'all';
  q?: string;
  page?: number;
  page_size?: number;
}

export interface ListAdminReportsParams {
  status?: ResourceReportStatus | 'all';
  source_kind?: ResourceSourceKind;
  page?: number;
  page_size?: number;
}

export function listPublicResources(
  params: ListPublicResourcesParams = {},
  signal?: AbortSignal,
): Promise<ListResponse<ResourceLibraryItemView>> {
  const query: Record<string, string | number | boolean | undefined> = {
    page: params.page,
    per_page: params.per_page,
    sort: params.sort,
  };
  if (params.q && params.q.trim()) query.q = params.q.trim();
  if (params.kind) query.kind = params.kind;
  if (params.tag && params.tag.trim()) query.tag = params.tag.trim();
  if (params.event_id) query.event_id = params.event_id;
  if (params.series_id) query.series_id = params.series_id;
  if (params.featured) query.featured = true;

  return apiFetch<ListResponse<ResourceLibraryItemView>>('/api/v1/resources', {
    query,
    signal,
  });
}

export function getResourceFacets(signal?: AbortSignal): Promise<ResourceFacetsView> {
  return apiFetch<ResourceFacetsView>('/api/v1/resources/facets', { signal });
}

export function getResourceSlideDownloadUrl(
  submissionId: string,
): Promise<SubmissionDownloadUrlResponse> {
  return apiFetch<SubmissionDownloadUrlResponse>(
    `/api/v1/resources/slides/${encodeURIComponent(submissionId)}/download`,
  );
}

export function trackResourceAccess(
  sourceKind: ResourceSourceKind,
  targetPid: string,
): Promise<ResourceTrackResponseView> {
  return apiFetch<ResourceTrackResponseView>(
    `/api/v1/resources/${encodeURIComponent(sourceKind)}/${encodeURIComponent(targetPid)}/track`,
    {
      method: 'POST',
    },
  );
}

export function submitResourceReport(
  payload: CreateResourceReportRequest,
): Promise<ResourceReportReceiptView> {
  return apiFetch<ResourceReportReceiptView>('/api/v1/resources/reports', {
    method: 'POST',
    body: payload,
  });
}

export function listAdminResources(
  params: ListAdminResourcesParams = {},
  signal?: AbortSignal,
): Promise<ListResponse<AdminCuratedResourceView>> {
  const query: Record<string, string | number | boolean | undefined> = {
    page: params.page,
    page_size: params.page_size,
  };
  if (params.event_id) query.event_id = params.event_id;
  if (params.status) query.status = params.status;
  if (params.health_status) query.health_status = params.health_status;
  if (params.q && params.q.trim()) query.q = params.q.trim();

  return apiFetch<ListResponse<AdminCuratedResourceView>>('/api/v1/admin/resources', {
    query,
    signal,
  });
}

export function createAdminResource(
  payload: CreateCuratedResourceRequest,
): Promise<AdminCuratedResourceView> {
  return apiFetch<AdminCuratedResourceView>('/api/v1/admin/resources', {
    method: 'POST',
    body: payload,
  });
}

export function updateAdminResource(
  resourceId: string,
  payload: UpdateCuratedResourceRequest,
): Promise<AdminCuratedResourceView> {
  return apiFetch<AdminCuratedResourceView>(
    `/api/v1/admin/resources/${encodeURIComponent(resourceId)}`,
    {
      method: 'PATCH',
      body: payload,
    },
  );
}

export function listAdminResourceReports(
  params: ListAdminReportsParams = {},
  signal?: AbortSignal,
): Promise<ListResponse<AdminResourceReportView>> {
  const query: Record<string, string | number | boolean | undefined> = {
    page: params.page,
    page_size: params.page_size,
  };
  if (params.status) query.status = params.status;
  if (params.source_kind) query.source_kind = params.source_kind;

  return apiFetch<ListResponse<AdminResourceReportView>>('/api/v1/admin/resources/reports', {
    query,
    signal,
  });
}

export function resolveAdminResourceReport(
  reportId: string,
  payload: ResolveResourceReportRequest,
): Promise<AdminResourceReportView> {
  return apiFetch<AdminResourceReportView>(
    `/api/v1/admin/resources/reports/${encodeURIComponent(reportId)}`,
    {
      method: 'PATCH',
      body: payload,
    },
  );
}

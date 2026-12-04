import { apiFetch, uploadMultipartFormData } from './api';
import type {
  AdminEventPhotoAlbumView,
  AdminEventPhotoView,
  AdminEventPhotosOverviewView,
  AdminPhotoTakedownListView,
  AdminPhotoTakedownRequestView,
  EventPhotoGalleryView,
  PhotoTakedownRequestView,
  UpdateEventPhotoAlbumRequest,
  UpdateEventPhotoRequest,
} from '../types/api';

export type AlbumVisibility = 'hidden' | 'participants_only' | 'public';
export type PhotoTakedownStatus = 'pending' | 'approved_removed' | 'dismissed';
export type PhotoTakedownFilterStatus = PhotoTakedownStatus | 'all';
export type PhotoTakedownDecision = 'approve_remove' | 'dismiss';

export const EVENT_PHOTO_MAX_BYTES = 10 * 1024 * 1024;
export const EVENT_PHOTO_ALLOWED_MIMES = new Set([
  'image/jpeg',
  'image/png',
  'image/webp',
]);

export function createPhotoUploadAttemptId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  const bytes = new Uint8Array(16);
  if (typeof crypto !== 'undefined' && typeof crypto.getRandomValues === 'function') {
    crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < bytes.length; i += 1) {
      bytes[i] = Math.floor(Math.random() * 256);
    }
  }
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

export function isSupportedEventPhotoFile(file: File): boolean {
  const normalizedType = file.type.trim().toLowerCase();
  if (EVENT_PHOTO_ALLOWED_MIMES.has(normalizedType)) {
    return true;
  }
  if (!normalizedType) {
    return /\.(jpe?g|png|webp)$/i.test(file.name);
  }
  return false;
}

export interface ListPublicEventPhotosOptions {
  featuredOnly?: boolean;
  page?: number;
  pageSize?: number;
}

export function getPublicEventPhotos(
  eventId: string,
  options: ListPublicEventPhotosOptions = {},
  signal?: AbortSignal,
): Promise<EventPhotoGalleryView> {
  return apiFetch<EventPhotoGalleryView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/photos`,
    {
      query: {
        featured_only: options.featuredOnly ? true : undefined,
        page: options.page,
        page_size: options.pageSize,
      },
      signal,
    },
  );
}

export function createPhotoTakedownRequest(
  eventId: string,
  photoId: string,
  reason: string,
): Promise<PhotoTakedownRequestView> {
  return apiFetch<PhotoTakedownRequestView>(
    `/api/v1/events/${encodeURIComponent(eventId)}/photos/${encodeURIComponent(photoId)}/takedown-requests`,
    {
      method: 'POST',
      body: { reason },
      retryOnTransient: false,
    },
  );
}

export function getAdminEventPhotos(
  eventId: string,
  signal?: AbortSignal,
): Promise<AdminEventPhotosOverviewView> {
  return apiFetch<AdminEventPhotosOverviewView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/photos`,
    { signal },
  );
}

export function updateAdminEventPhotoAlbum(
  eventId: string,
  payload: UpdateEventPhotoAlbumRequest,
): Promise<AdminEventPhotoAlbumView> {
  return apiFetch<AdminEventPhotoAlbumView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/photo-album`,
    {
      method: 'PATCH',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export interface UploadAdminEventPhotoOptions {
  eventId: string;
  file: File;
  attemptId: string;
  caption?: string;
  altText?: string;
  isFeatured?: boolean;
  signal?: AbortSignal;
}

export function uploadAdminEventPhoto(
  options: UploadAdminEventPhotoOptions,
): Promise<AdminEventPhotoView> {
  const path = `/api/v1/admin/events/${encodeURIComponent(options.eventId)}/photos`;
  const formData = new FormData();
  formData.append('file', options.file);
  if (options.caption !== undefined && options.caption.trim() !== '') {
    formData.append('caption', options.caption.trim());
  }
  if (options.altText !== undefined && options.altText.trim() !== '') {
    formData.append('alt_text', options.altText.trim());
  }
  if (options.isFeatured !== undefined) {
    formData.append('is_featured', options.isFeatured ? 'true' : 'false');
  }

  return uploadMultipartFormData<AdminEventPhotoView>({
    path,
    method: 'POST',
    formData,
    headers: {
      'Upload-Attempt-ID': options.attemptId,
    },
    payloadTooLargeCode: 'event_photo_payload_too_large',
    networkErrorDescription:
      'Could not connect to the server while uploading the event photo. Try again.',
    signal: options.signal,
  });
}

export function updateAdminEventPhoto(
  eventId: string,
  photoId: string,
  payload: UpdateEventPhotoRequest,
): Promise<AdminEventPhotoView> {
  return apiFetch<AdminEventPhotoView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/photos/${encodeURIComponent(photoId)}`,
    {
      method: 'PATCH',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function reorderAdminEventPhotos(
  eventId: string,
  photoIds: string[],
): Promise<AdminEventPhotosOverviewView> {
  return apiFetch<AdminEventPhotosOverviewView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/photos/order`,
    {
      method: 'PUT',
      body: { photo_ids: photoIds },
      retryOnTransient: false,
    },
  );
}

export function deleteAdminEventPhoto(eventId: string, photoId: string): Promise<void> {
  return apiFetch<void>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/photos/${encodeURIComponent(photoId)}`,
    {
      method: 'DELETE',
      retryOnTransient: false,
    },
  );
}

export interface ListAdminPhotoTakedownsOptions {
  status?: PhotoTakedownFilterStatus;
  page?: number;
  pageSize?: number;
}

export function listAdminPhotoTakedowns(
  eventId: string,
  options: ListAdminPhotoTakedownsOptions = {},
  signal?: AbortSignal,
): Promise<AdminPhotoTakedownListView> {
  return apiFetch<AdminPhotoTakedownListView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/photo-takedown-requests`,
    {
      query: {
        status: options.status,
        page: options.page,
        page_size: options.pageSize,
      },
      signal,
    },
  );
}

export function resolveAdminPhotoTakedown(
  eventId: string,
  requestId: string,
  decision: PhotoTakedownDecision,
  resolutionNote?: string | null,
): Promise<AdminPhotoTakedownRequestView> {
  const trimmedNote = resolutionNote?.trim();
  return apiFetch<AdminPhotoTakedownRequestView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/photo-takedown-requests/${encodeURIComponent(requestId)}/resolve`,
    {
      method: 'POST',
      body: {
        decision,
        resolution_note: trimmedNote ? trimmedNote : null,
      },
      retryOnTransient: false,
    },
  );
}

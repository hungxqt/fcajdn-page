import { apiFetch } from './api';
import type {
  AdminSpeakerSubmissionView,
  AdminSubmissionSchedulePatchPayload,
  SpeakerSubmissionView,
  SubmissionDownloadUrlResponse,
  SubmissionFileView,
  SubmissionUploadInitResponse,
} from '../types/api';

/**
 * Submission file API client aligned with `@storage` canonical M3 contract (#10):
 * - POST   /api/v1/me/speaker-submissions/{submission_id}/files
 * - POST   /api/v1/me/speaker-submissions/{submission_id}/files/{file_id}/complete
 * - DELETE /api/v1/me/speaker-submissions/{submission_id}/files/{file_id}
 * - GET    /api/v1/me/speaker-submissions/{submission_id}/files/{file_id}/download-url
 * - GET    /api/v1/admin/speaker-submissions/{submission_id}/files/{file_id}/download-url
 */
export async function initSubmissionFileUpload(
  submissionId: string,
  payload: {
    filename: string;
    content_type: string;
    size_bytes: number;
  },
): Promise<SubmissionUploadInitResponse> {
  return apiFetch<SubmissionUploadInitResponse>(
    `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}/files`,
    {
      method: 'POST',
      body: payload,
    },
  );
}

export async function completeSubmissionFileUpload(
  submissionId: string,
  fileId: string,
): Promise<SubmissionFileView> {
  return apiFetch<SubmissionFileView>(
    `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}/files/${encodeURIComponent(fileId)}/complete`,
    {
      method: 'POST',
      retryOnTransient: true,
      maxAttempts: 3,
    },
  );
}

export async function deleteSubmissionFile(submissionId: string, fileId: string): Promise<void> {
  return apiFetch<void>(
    `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}/files/${encodeURIComponent(fileId)}`,
    {
      method: 'DELETE',
    },
  );
}

export async function getOwnSubmissionFileDownloadUrl(
  submissionId: string,
  fileId: string,
): Promise<SubmissionDownloadUrlResponse> {
  return apiFetch<SubmissionDownloadUrlResponse>(
    `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}/files/${encodeURIComponent(fileId)}/download-url`,
  );
}

export async function getAdminSubmissionFileDownloadUrl(
  submissionId: string,
  fileId: string,
): Promise<SubmissionDownloadUrlResponse> {
  return apiFetch<SubmissionDownloadUrlResponse>(
    `/api/v1/admin/speaker-submissions/${encodeURIComponent(submissionId)}/files/${encodeURIComponent(fileId)}/download-url`,
  );
}

/** API-75: Confirmed participant / Admin presigned GET URL for shared program slides. */
export async function getProgramSharedSlideDownloadUrl(
  eventId: string,
  submissionId: string,
): Promise<SubmissionDownloadUrlResponse> {
  return apiFetch<SubmissionDownloadUrlResponse>(
    `/api/v1/events/${encodeURIComponent(eventId)}/program/${encodeURIComponent(submissionId)}/slides/download-url`,
  );
}

/** API-74: Speaker owner toggle for `speaker_share_slides` and optional `speaker_allow_public_slides`. */
export async function updateMySubmissionSlideSharing(
  submissionId: string,
  speakerShareSlides: boolean,
  speakerAllowPublicSlides?: boolean,
): Promise<SpeakerSubmissionView> {
  const body: {
    speaker_share_slides: boolean;
    speaker_allow_public_slides?: boolean;
  } = { speaker_share_slides: speakerShareSlides };
  if (typeof speakerAllowPublicSlides === 'boolean') {
    body.speaker_allow_public_slides = speakerAllowPublicSlides;
  }
  return apiFetch<SpeakerSubmissionView>(
    `/api/v1/me/speaker-submissions/${encodeURIComponent(submissionId)}/slide-sharing`,
    {
      method: 'PATCH',
      body,
    },
  );
}

/** API-73: Admin session schedule & two-party slide-sharing approval PATCH. */
export async function updateAdminSubmissionSchedule(
  submissionId: string,
  payload: AdminSubmissionSchedulePatchPayload,
): Promise<AdminSpeakerSubmissionView> {
  return apiFetch<AdminSpeakerSubmissionView>(
    `/api/v1/admin/speaker-submissions/${encodeURIComponent(submissionId)}/schedule`,
    {
      method: 'PATCH',
      body: payload,
    },
  );
}

export function extractPresignedDownloadUrl(res: SubmissionDownloadUrlResponse): string | null {
  return res.download_url || res.url || null;
}

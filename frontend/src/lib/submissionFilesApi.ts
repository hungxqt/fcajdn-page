import { apiFetch } from './api';
import type {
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

export function extractPresignedDownloadUrl(res: SubmissionDownloadUrlResponse): string | null {
  return res.url ?? res.download_url ?? null;
}

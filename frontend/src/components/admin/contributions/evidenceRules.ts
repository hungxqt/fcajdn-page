import { ApiError } from "../../../lib/api";
import {
  EVIDENCE_ACCEPTED_TYPES,
  EVIDENCE_MAX_BYTES,
  EVIDENCE_TOO_LARGE_CODE,
} from "../../../lib/contributionsApi";
import { getFriendlyErrorMessage } from "../../../lib/errors";

export const EVIDENCE_TOO_LARGE_MESSAGE = "The file exceeds the 10 MiB limit.";
export const EVIDENCE_TYPE_MESSAGE = "Select a PDF, PNG, JPEG or WebP file.";
export const EVIDENCE_MAX_ITEMS = 3;

/** The pre-upload check of design 5.2: type, then size. `null` when the file can be sent. */
export function evidenceFileProblem(file: File): string | null {
  if (!(EVIDENCE_ACCEPTED_TYPES as readonly string[]).includes(file.type)) {
    return EVIDENCE_TYPE_MESSAGE;
  }
  if (file.size > EVIDENCE_MAX_BYTES) return EVIDENCE_TOO_LARGE_MESSAGE;
  return null;
}

/** Any 413 from the evidence route, including nginx's own HTML 413, reads the same message. */
export function evidenceUploadErrorMessage(err: unknown): string {
  if (err instanceof ApiError && (err.status === 413 || err.code === EVIDENCE_TOO_LARGE_CODE)) {
    return EVIDENCE_TOO_LARGE_MESSAGE;
  }
  return getFriendlyErrorMessage(err);
}

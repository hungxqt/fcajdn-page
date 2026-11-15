import { describe, expect, it } from 'vitest';
import { ApiError } from '../api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../errors';
import {
  computeEffectiveSubmissionStatus,
  formatEventDateTime,
  formatFileSize,
} from '../format';
import {
  MAX_SLIDE_SIZE_BYTES,
  parseTagsInput,
  validatePassword,
  validateSlideFile,
} from '../validation';

describe('validation, errors, and formatting helpers', () => {
  it('enforces password bounds 12..128', () => {
    expect(validatePassword('short')).not.toBeNull();
    expect(validatePassword('a'.repeat(12))).toBeNull();
    expect(validatePassword('a'.repeat(129))).not.toBeNull();
  });

  it('parses and validates speaker tags', () => {
    const ok = parseTagsInput('rust, architecture, rust');
    expect(ok.error).toBeNull();
    expect(ok.tags).toEqual(['rust', 'architecture']);

    const tooShort = parseTagsInput('a');
    expect(tooShort.error).not.toBeNull();

    const tooMany = parseTagsInput('t1,t2,t3,t4,t5,t6,t7,t8,t9,t10,t11');
    expect(tooMany.error).not.toBeNull();
  });

  it('enforces .pdf and .pptx up to 25 MiB on slide files', () => {
    const validPdf = new File([new Uint8Array(1024)], 'slides.pdf', {
      type: 'application/pdf',
    });
    expect(validateSlideFile(validPdf)).toBeNull();

    const badExt = new File([new Uint8Array(1024)], 'notes.odp', {
      type: 'application/vnd.oasis.opendocument.presentation',
    });
    expect(validateSlideFile(badExt)).not.toBeNull();

    const tooBig = {
      name: 'huge.pptx',
      size: MAX_SLIDE_SIZE_BYTES + 1,
      type: 'application/vnd.openxmlformats-officedocument.presentationml.presentation',
    } as File;
    expect(validateSlideFile(tooBig)).toContain('25 MB');
  });

  it('maps v1.3 domain & storage validation errors cleanly', () => {
    const conflict = new ApiError({
      status: 409,
      code: 'participation_conflict',
      description: 'conflict',
    });
    expect(getFriendlyErrorMessage(conflict)).toContain('một vai trò');

    const selfReview = new ApiError({
      status: 403,
      code: 'cannot_review_own_submission',
      description: 'cannot review',
    });
    expect(getFriendlyErrorMessage(selfReview)).toContain('tự duyệt');

    const storageSigErr = new ApiError({
      status: 400,
      code: 'validation_failed',
      description: 'validation failed',
      errors: {
        file: [{ code: 'file_signature_mismatch', message: 'Invalid PDF header' }],
        topic_title: [{ code: 'length', message: 'Too short' }],
      },
    });
    expect(getFriendlyErrorMessage(storageSigErr)).toContain('PDF hoặc PPTX');
    expect(extractFieldErrors(storageSigErr).topic_title).toBe('Too short');
  });

  it('computes effective submission status and formats timezone & size', () => {
    expect(computeEffectiveSubmissionStatus('pending', 'cancelled')).toBe('event_cancelled');
    expect(computeEffectiveSubmissionStatus('approved', 'completed')).toBe('event_completed');
    expect(computeEffectiveSubmissionStatus('rejected', 'cancelled')).toBe('rejected');

    expect(formatFileSize(1024 * 1024)).toBe('1.00 MB');
    expect(formatEventDateTime('2026-06-15T10:00:00Z', 'Asia/Ho_Chi_Minh')).toContain(
      'Asia/Ho_Chi_Minh',
    );
  });
});

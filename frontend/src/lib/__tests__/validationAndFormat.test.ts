import { describe, expect, it } from 'vitest';
import { ApiError } from '../api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../errors';
import { computeEffectiveSubmissionStatus, formatEventDateTime, formatFileSize } from '../format';
import { MAX_SLIDE_SIZE_BYTES, parseTagsInput, validatePassword, validateSlideFile } from '../validation';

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
    expect(parseTagsInput('a').error).not.toBeNull();
    expect(parseTagsInput('t1,t2,t3,t4,t5,t6,t7,t8,t9,t10,t11').error).not.toBeNull();
  });

  it('enforces .pdf and .pptx up to 25 MiB', () => {
    const validPdf = new File([new Uint8Array(1024)], 'slides.pdf', { type: 'application/pdf' });
    expect(validateSlideFile(validPdf)).toBeNull();
    const badExt = new File([new Uint8Array(1024)], 'notes.odp', {
      type: 'application/vnd.oasis.opendocument.presentation',
    });
    expect(validateSlideFile(badExt)).not.toBeNull();
    const tooBig = {
      name: 'huge.pptx', size: MAX_SLIDE_SIZE_BYTES + 1,
      type: 'application/vnd.openxmlformats-officedocument.presentationml.presentation',
    } as File;
    expect(validateSlideFile(tooBig)).toContain('25 MB');
  });

  it('maps domain and storage validation errors to English without backend text', () => {
    const conflict = new ApiError({ status: 409, code: 'participation_conflict', description: 'raw' });
    expect(getFriendlyErrorMessage(conflict)).toContain('active application of this type');
    const selfReview = new ApiError({ status: 403, code: 'cannot_review_own_submission', description: 'raw' });
    expect(getFriendlyErrorMessage(selfReview)).toContain('your own proposal');
    const storageSigErr = new ApiError({
      status: 400,
      code: 'validation_failed',
      description: 'raw',
      errors: {
        file: [{ code: 'file_signature_mismatch', message: 'Backend message' }],
        topic_title: [{ code: 'length', message: 'Backend message' }],
      },
    });
    expect(getFriendlyErrorMessage(storageSigErr)).toContain('valid PDF or PPTX');
    expect(extractFieldErrors(storageSigErr).topic_title).toBe('This value has an invalid length.');

    const unknown = new ApiError({
      status: 500,
      code: 'future_backend_code',
      description: '\u0054h\u00f4ng b\u00e1o m\u00e1y ch\u1ee7 kh\u00f4ng \u0111\u01b0\u1ee3c hi\u1ec3n th\u1ecb',
    });
    expect(getFriendlyErrorMessage(unknown)).toBe('Something went wrong. Please try again.');
  });

  it('computes effective proposal status and formats local time and size', () => {
    expect(computeEffectiveSubmissionStatus('pending', 'cancelled')).toBe('event_cancelled');
    expect(computeEffectiveSubmissionStatus('approved', 'completed')).toBe('event_completed');
    expect(computeEffectiveSubmissionStatus('rejected', 'cancelled')).toBe('rejected');
    expect(formatFileSize(1024 * 1024)).toBe('1.00 MB');
    expect(formatEventDateTime('2026-06-15T10:00:00Z')).toBe('06/15/2026, 05:00 PM');
  });
});

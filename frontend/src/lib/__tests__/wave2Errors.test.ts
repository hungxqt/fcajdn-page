import { describe, expect, it } from 'vitest';
import { ApiError } from '../api';
import { getFriendlyErrorMessage } from '../errors';

describe('Wave 2 API error code mappings (F7, F8, F12)', () => {
  it('maps file_integrity_mismatch to actionable English guidance', () => {
    const msg = getFriendlyErrorMessage(new ApiError({
      status: 409, code: 'file_integrity_mismatch', description: 'SHA-256 verification failed',
    }));
    expect(msg).toContain('integrity signature');
    expect(msg).toContain('upload a new file');
  });

  it('maps event cover concurrency, conflict, and availability codes', () => {
    expect(getFriendlyErrorMessage(new ApiError({ status: 409, code: 'concurrent_upload_in_progress', description: '' })))
      .toContain('event cover upload');
    expect(getFriendlyErrorMessage(new ApiError({ status: 409, code: 'banner_upload_in_progress', description: '' })))
      .toContain('event cover upload');
    expect(getFriendlyErrorMessage(new ApiError({ status: 412, code: 'precondition_failed', description: '' })))
      .toContain('Refresh the page');
    expect(getFriendlyErrorMessage(new ApiError({ status: 412, code: 'banner_version_conflict', description: '' })))
      .toContain('event cover was updated');
    expect(getFriendlyErrorMessage(new ApiError({ status: 404, code: 'banner_unavailable', description: '' })))
      .toContain('not available');
  });

  it('maps account lifecycle and verified email change codes', () => {
    expect(getFriendlyErrorMessage(new ApiError({ status: 403, code: 'account_deactivated', description: '' })))
      .toContain('deactivated');
    expect(getFriendlyErrorMessage(new ApiError({ status: 409, code: 'cannot_deactivate_last_admin', description: '' })))
      .toContain('last active admin');
    expect(getFriendlyErrorMessage(new ApiError({ status: 400, code: 'same_as_current', description: '' })))
      .toContain('current address');
  });
});

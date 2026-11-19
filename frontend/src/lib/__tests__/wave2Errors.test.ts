import { describe, expect, it } from 'vitest';
import { ApiError } from '../api';
import { getFriendlyErrorMessage } from '../errors';

describe('Wave 2 API error code mappings (F7, F8, F12)', () => {
  it('maps Finding 12 file_integrity_mismatch to actionable Vietnamese guidance', () => {
    const msg = getFriendlyErrorMessage(
      new ApiError({
        status: 409,
        code: 'file_integrity_mismatch',
        description: 'SHA-256 verification failed',
      }),
    );
    expect(msg).toContain('chữ ký toàn vẹn ban đầu');
    expect(msg).toContain('tải lại tệp mới');
  });

  it('maps Finding 7 event banner concurrency, conflict, and availability codes', () => {
    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 409, code: 'concurrent_upload_in_progress', description: '' }),
      ),
    ).toContain('tải ảnh bìa sự kiện');

    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 409, code: 'banner_upload_in_progress', description: '' }),
      ),
    ).toContain('tải ảnh bìa sự kiện');

    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 412, code: 'precondition_failed', description: '' }),
      ),
    ).toContain('làm mới trang');

    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 412, code: 'banner_version_conflict', description: '' }),
      ),
    ).toContain('Ảnh bìa sự kiện vừa được cập nhật');

    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 404, code: 'banner_unavailable', description: '' }),
      ),
    ).toContain('hiện không khả dụng');
  });

  it('maps Finding 8 account lifecycle & verified email change codes', () => {
    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 403, code: 'account_deactivated', description: '' }),
      ),
    ).toContain('đã được đóng');

    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 409, code: 'cannot_deactivate_last_admin', description: '' }),
      ),
    ).toContain('Admin hoạt động cuối cùng');

    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 400, code: 'same_as_current', description: '' }),
      ),
    ).toContain('khác địa chỉ email hiện tại');
  });
});

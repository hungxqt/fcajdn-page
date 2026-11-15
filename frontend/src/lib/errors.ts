import { ApiError } from './api';
import type { FieldValidationError } from '../types/api';

const ERROR_MESSAGES: Record<string, string> = {
  // Auth & Account
  invalid_credentials: 'Email hoặc mật khẩu không đúng.',
  email_not_verified: 'Vui lòng xác nhận email trước khi đăng nhập.',
  account_suspended: 'Tài khoản của bạn đang bị tạm khóa.',
  email_already_exists: 'Email này đã được đăng ký.',
  invalid_current_password: 'Mật khẩu hiện tại không đúng.',
  password_unchanged: 'Mật khẩu mới phải khác mật khẩu hiện tại.',
  invalid_token: 'Liên kết không hợp lệ hoặc đã hết hạn.',
  token_expired: 'Liên kết đã hết hạn. Vui lòng yêu cầu gửi lại email mới.',
  token_already_used: 'Liên kết này đã được sử dụng trước đó.',
  unauthorized: 'Phiên đăng nhập đã hết hạn. Vui lòng đăng nhập lại.',
  forbidden: 'Bạn không có quyền thực hiện thao tác này.',
  invalid_role: 'Vai trò được chọn không hợp lệ.',
  cannot_review_own_submission: 'Bạn không thể tự duyệt đề xuất của chính mình.',

  // Events & Registrations
  event_not_found: 'Sự kiện không tồn tại hoặc đã bị gỡ.',
  event_not_open_for_registration: 'Sự kiện hiện không mở đăng ký.',
  registration_window_closed: 'Đã quá thời hạn đăng ký tham dự.',
  cancellation_window_closed: 'Đã quá thời hạn hủy đăng ký cho sự kiện này.',
  event_full: 'Sự kiện đã đủ số lượng người tham dự.',
  already_registered: 'Bạn đã đăng ký tham dự sự kiện này.',
  participation_conflict:
    'Bạn chỉ có thể tham gia với một vai trò (Người tham dự hoặc Diễn giả) cho mỗi sự kiện.',
  already_cancelled: 'Đăng ký này đã được hủy trước đó.',
  invalid_event_state: 'Thao tác không hợp lệ ở trạng thái hiện tại của sự kiện.',
  cannot_edit_non_draft_or_published: 'Không thể chỉnh sửa sự kiện đã kết thúc hoặc đã hủy.',
  cannot_delete_non_draft: 'Chỉ có thể xóa sự kiện đang ở trạng thái bản nháp.',

  // Speaker Submissions & Slide Storage
  speaker_applications_disabled: 'Sự kiện này không mở nhận đăng ký diễn giả.',
  speaker_application_window_closed: 'Đã quá thời hạn nộp đề xuất diễn giả.',
  speaker_quota_full: 'Sự kiện đã đạt số lượng diễn giả tối đa.',
  submission_not_found: 'Không tìm thấy đề xuất diễn giả.',
  submission_not_editable: 'Không thể chỉnh sửa đề xuất ở trạng thái hiện tại.',
  submission_not_withdrawable: 'Không thể rút đề xuất ở trạng thái hiện tại.',
  submission_already_reviewed: 'Đề xuất này đã được xét duyệt trước đó.',
  submission_invalid_state: 'Trạng thái đề xuất không hợp lệ cho thao tác này.',
  review_note_required: 'Vui lòng nhập lý do từ chối đề xuất.',
  materials_window_closed: 'Đã quá thời hạn nộp hoặc chỉnh sửa slide cho sự kiện này.',
  upload_limit_reached: 'Bạn đã đạt giới hạn số lần tải slide trong giờ qua. Vui lòng thử lại sau.',
  upload_expired: 'Phiên tải tệp lên đã hết hạn. Vui lòng chọn tệp và tải lại.',
  upload_not_pending: 'Phiên tải tệp không còn ở trạng thái chờ hoàn tất.',
  extension_not_allowed: 'Chỉ chấp nhận tệp định dạng .pdf hoặc .pptx.',
  content_type_mismatch: 'Định dạng tệp (Content-Type) không khớp với phần mở rộng của tệp.',
  file_too_large: 'Tệp vượt quá giới hạn dung lượng 25 MB.',
  unsupported_file_type: 'Chỉ chấp nhận tệp định dạng .pdf hoặc .pptx.',
  file_missing: 'Tệp chưa xuất hiện trên kho lưu trữ. Vui lòng thử lại.',
  file_size_mismatch: 'Dung lượng tệp đã tải lên không khớp. Vui lòng tải lại tệp.',
  file_signature_mismatch: 'Nội dung tệp không khớp với định dạng PDF hoặc PPTX hợp lệ.',
  storage_unavailable: 'Kho lưu trữ tạm thời bận. Vui lòng thử lại sau ít phút.',
  storage_not_configured: 'Dịch vụ lưu trữ tệp chưa được cấu hình.',
  service_unavailable: 'Hệ thống tạm thời bận. Vui lòng thử lại sau giây lát.',
  rate_limited: 'Bạn thao tác quá nhanh. Vui lòng chờ một lát rồi thử lại.',
  network_error: 'Không thể kết nối đến máy chủ. Vui lòng kiểm tra đường truyền.',
};

export function getFriendlyErrorMessage(err: unknown): string {
  if (err instanceof ApiError) {
    if (err.code === 'validation_failed' && err.errors) {
      for (const value of Object.values(err.errors)) {
        if (Array.isArray(value) && value.length > 0) {
          const first = value[0] as Partial<FieldValidationError> | string;
          if (typeof first === 'object' && first) {
            if (first.code && ERROR_MESSAGES[first.code]) {
              return ERROR_MESSAGES[first.code];
            }
            if (first.message) {
              return first.message;
            }
          }
        }
      }
    }
    if (ERROR_MESSAGES[err.code]) {
      return ERROR_MESSAGES[err.code];
    }
    return err.description || `Đã xảy ra lỗi (${err.code}).`;
  }
  if (err instanceof Error) {
    return err.message;
  }
  return 'Đã xảy ra lỗi không xác định.';
}

export function extractFieldErrors(err: unknown): Record<string, string> {
  if (!(err instanceof ApiError) || !err.errors) {
    return {};
  }
  const result: Record<string, string> = {};
  for (const [field, value] of Object.entries(err.errors)) {
    if (Array.isArray(value) && value.length > 0) {
      const first = value[0] as Partial<FieldValidationError> | string;
      if (typeof first === 'string') {
        result[field] = first;
      } else if (first && typeof first.message === 'string' && first.message) {
        result[field] = first.message;
      } else if (first && typeof first.code === 'string') {
        result[field] = ERROR_MESSAGES[first.code] ?? first.code;
      }
    } else if (typeof value === 'string') {
      result[field] = value;
    }
  }
  return result;
}

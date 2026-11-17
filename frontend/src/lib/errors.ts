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
  last_admin_protected: 'Không thể hạ vai trò của Admin hoạt động cuối cùng.',
  cannot_review_own_submission: 'Bạn không thể tự duyệt đề xuất của chính mình.',

  // Events & Registrations
  not_found: 'Không tìm thấy tài nguyên yêu cầu.',
  event_not_found: 'Sự kiện không tồn tại hoặc đã bị gỡ.',
  event_not_open_for_registration: 'Sự kiện hiện không mở đăng ký.',
  registration_window_closed: 'Đã quá thời hạn đăng ký tham dự.',
  cancellation_window_closed: 'Đã quá thời hạn hủy đăng ký cho sự kiện này.',
  withdrawal_window_closed: 'Không thể rút đơn sau thời điểm bắt đầu sự kiện.',
  event_full: 'Sự kiện đã đủ số lượng người tham dự hoặc đang có người trong danh sách chờ.',
  event_not_full: 'Sự kiện vẫn còn chỗ — hãy nộp đơn đăng ký tham dự thay vì vào danh sách chờ.',
  already_waitlisted: 'Bạn đã có tên trong danh sách chờ của sự kiện này.',
  registration_not_waitlisted: 'Mục này không còn nằm trong danh sách chờ.',
  waitlist_fifo_violation: 'Mục này không đứng đầu danh sách chờ. Hãy chọn ưu tiên ngoại lệ kèm lý do nếu cần.',
  registration_window_closed_for_fallback: 'Đã quá hạn đăng ký tham dự nên không thể bật đăng ký dự phòng.',
  already_registered: 'Bạn đã đăng ký tham dự sự kiện này.',
  already_applied: 'Bạn đã gửi đơn đăng ký tham dự sự kiện này và đơn đang chờ duyệt.',
  registration_not_pending: 'Đơn đăng ký này không còn ở trạng thái chờ duyệt.',
  registration_not_active: 'Đơn đăng ký đã bị từ chối nên không thể hủy hoặc rút.',
  application_limit_reached: 'Bạn đã đạt giới hạn số lần nộp đơn đăng ký cho sự kiện này.',
  participation_conflict:
    'Bạn chỉ có thể tham gia với một vai trò (Người tham dự hoặc Diễn giả) cho mỗi sự kiện.',
  already_cancelled: 'Đăng ký này đã được hủy trước đó.',
  invalid_event_state: 'Thao tác không hợp lệ ở trạng thái hiện tại của sự kiện.',
  invalid_state_transition: 'Trạng thái hiện tại không cho phép thực hiện thao tác này.',
  capacity_below_registrations: 'Sức chứa không được thấp hơn số người đã được xác nhận.',
  cannot_edit_non_draft_or_published: 'Không thể chỉnh sửa sự kiện đã kết thúc hoặc đã hủy.',
  cannot_delete_non_draft: 'Chỉ có thể xóa sự kiện đang ở trạng thái bản nháp.',

  // Speaker Submissions & Slide Storage
  speaker_applications_disabled: 'Sự kiện này không mở nhận đăng ký diễn giả.',
  speaker_application_window_closed: 'Đã quá thời hạn nộp đề xuất diễn giả.',
  event_not_open_for_speaker_applications: 'Sự kiện hiện không nhận đề xuất diễn giả.',
  speaker_quota_full: 'Sự kiện đã đạt số lượng diễn giả tối đa.',
  speaker_limit_reached: 'Sự kiện đã đủ số lượng diễn giả được duyệt.',
  speaker_limit_below_approved: 'Giới hạn diễn giả không được thấp hơn số diễn giả đã duyệt.',
  submission_not_found: 'Không tìm thấy đề xuất diễn giả.',
  submission_not_editable: 'Không thể chỉnh sửa đề xuất ở trạng thái hiện tại.',
  submission_not_withdrawable: 'Không thể rút đề xuất ở trạng thái hiện tại.',
  submission_already_reviewed: 'Đề xuất này đã được xét duyệt trước đó.',
  submission_not_pending: 'Đề xuất không còn ở trạng thái chờ duyệt.',
  submission_invalid_state: 'Trạng thái đề xuất không hợp lệ cho thao tác này.',
  applicant_not_active: 'Tài khoản người nộp đang bị tạm khóa.',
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
  internal_server_error: 'Hệ thống đang gặp sự cố khi xử lý yêu cầu. Vui lòng thử lại sau.',
  invalid_time: 'Bộ lọc thời gian không hợp lệ.',
  invalid_sort: 'Tham số sắp xếp không hợp lệ.',
  invalid_event_id: 'Mã sự kiện không hợp lệ.',
  too_many_requests: 'Bạn thao tác quá nhanh. Vui lòng chờ một lát rồi thử lại.',
  rate_limited: 'Bạn thao tác quá nhanh. Vui lòng chờ một lát rồi thử lại.',
  network_error: 'Không thể kết nối đến máy chủ. Vui lòng kiểm tra đường truyền.',

  // v1.5 Avatars, Manual Account Verification & Email Ownership
  payload_too_large: 'Ảnh vượt quá dung lượng tối đa 2 MiB.',
  unsupported_media_type: 'Định dạng ảnh không được hỗ trợ. Vui lòng chọn tệp JPEG, PNG hoặc WebP.',
  precondition_required:
    'Thiếu thông tin phiên bản ảnh đại diện hiện tại. Vui lòng đồng bộ lại và thử lại.',
  avatar_version_conflict:
    'Ảnh đại diện vừa được cập nhật ở nơi khác. Vui lòng kiểm tra trạng thái mới nhất trước khi tiếp tục.',
  avatar_upload_in_progress: 'Đang có một lần tải ảnh đại diện chưa hoàn tất.',
  avatar_upload_expired:
    'Phiên tải ảnh đại diện đã hết hạn. Vui lòng thử lại bằng một lần tải mới.',
  avatar_upload_retired:
    'Lần tải ảnh đại diện này đã kết thúc và không thể tiếp tục. Vui lòng thử lại với lần tải mới.',
  avatar_already_committed: 'Ảnh đại diện từ lần tải này đã được lưu thành công trước đó.',
  avatar_unavailable: 'Ảnh đại diện hiện không khả dụng trên hệ thống lưu trữ.',
  confirmation_required: 'Vui lòng xác nhận rõ ràng trước khi thực hiện thao tác.',
  at_least_one_setting_required: 'Vui lòng chọn ít nhất một cài đặt để cập nhật.',
  invalid_request: 'Dữ liệu yêu cầu không hợp lệ.',
  mime_mismatch: 'Nội dung tệp không khớp với định dạng ảnh JPEG, PNG hoặc WebP.',
  invalid_image: 'Tệp ảnh bị hỏng hoặc không phải ảnh hợp lệ. Vui lòng chọn tệp khác.',
  dimensions_out_of_range: 'Kích thước mỗi chiều của ảnh phải nằm trong khoảng từ 32 đến 4096 pixel.',
  animated_image: 'Không hỗ trợ ảnh động. Vui lòng chọn ảnh tĩnh JPEG, PNG hoặc WebP.',
  invalid_precondition: 'Thông tin phiên bản ảnh đại diện (If-Match) không hợp lệ.',

  // Tickets & Check-in
  ticket_not_issued: 'Vé tham dự chưa được cấp cho đơn này.',
  ticket_not_found: 'Không tìm thấy vé hợp lệ cho sự kiện đã chọn.',
  participation_ineligible: 'Vé không còn đủ điều kiện check-in.',
  participant_suspended: 'Tài khoản người tham gia đang bị tạm khóa nên không thể check-in.',
  check_in_unavailable: 'Cổng check-in hiện không khả dụng cho sự kiện này.',
  invalid_ticket_id: 'Mã vé không hợp lệ. Vui lòng nhập mã gồm 20 ký tự hệ thập lục phân (0-9, A-F).',
  invalid_qr_payload: 'Mã QR không hợp lệ.',

  // Raw HTTP status fallbacks (e.g. non-JSON proxy responses like 413/408/502/504)
  http_408: 'Yêu cầu quá thời gian chờ. Vui lòng kiểm tra lại trạng thái trước khi thử lại.',
  http_413: 'Ảnh vượt quá dung lượng tối đa 2 MiB.',
  http_415: 'Định dạng ảnh không được hỗ trợ. Vui lòng chọn tệp JPEG, PNG hoặc WebP.',
  http_428:
    'Thiếu thông tin phiên bản ảnh đại diện hiện tại. Vui lòng đồng bộ lại và thử lại.',
  http_429: 'Bạn thao tác quá nhanh. Vui lòng chờ một lát rồi thử lại.',
  http_502: 'Máy chủ tạm thời gián đoạn phản hồi. Vui lòng kiểm tra lại trạng thái.',
  http_503: 'Hệ thống tạm thời bận. Vui lòng thử lại sau giây lát.',
  http_504: 'Máy chủ phản hồi quá thời gian chờ. Vui lòng kiểm tra lại trạng thái.',
};

const FALLBACK_VALIDATION_MESSAGES: Record<string, string> = {
  required: 'Trường này là bắt buộc.',
  length: 'Độ dài giá trị không nằm trong giới hạn cho phép.',
  contains_nul: 'Nội dung chứa ký tự không hợp lệ.',
};

function getContextualErrorMessage(err: ApiError): string | null {
  const reason =
    err.errors && typeof err.errors.reason === 'string' ? err.errors.reason : null;

  if (err.code === 'event_not_open_for_registration' && reason) {
    switch (reason) {
      case 'started':
        return 'Sự kiện đã bắt đầu nên không thể phê duyệt đơn đăng ký.';
      case 'registration_closed':
        return 'Đã quá thời hạn nộp đơn đăng ký tham dự.';
      case 'cancelled':
        return 'Sự kiện đã bị hủy nên không thể đăng ký hoặc xét duyệt.';
      case 'completed':
        return 'Sự kiện đã kết thúc nên không thể đăng ký hoặc xét duyệt.';
      default:
        break;
    }
  }

  if (err.code === 'event_not_open_for_speaker_applications' && reason) {
    switch (reason) {
      case 'disabled':
        return 'Sự kiện này không mở nhận đăng ký diễn giả.';
      case 'closed':
        return 'Đã quá thời hạn nộp đề xuất diễn giả.';
      case 'cancelled':
        return 'Sự kiện đã bị hủy.';
      case 'completed':
        return 'Sự kiện đã kết thúc.';
      default:
        break;
    }
  }

  if (err.code === 'application_limit_reached') {
    const limit = err.errors && typeof err.errors.limit === 'number' ? err.errors.limit : null;
    if (limit !== null) {
      return `Bạn đã đạt giới hạn tối đa ${limit} lần nộp đơn đăng ký cho sự kiện này.`;
    }
  }

  if (err.code === 'invalid_request' && err.errors) {
    const ifMatch = err.errors.if_match;
    if (Array.isArray(ifMatch) && ifMatch.length > 0) {
      const first = ifMatch[0] as Partial<FieldValidationError> | undefined;
      if (first?.code && ERROR_MESSAGES[first.code]) {
        return ERROR_MESSAGES[first.code];
      }
    }
  }

  if (err.code === 'service_unavailable' && err.errors && typeof err.errors.upload === 'object' && err.errors.upload) {
    const uploadInfo = err.errors.upload as Record<string, unknown>;
    if (uploadInfo.state === 'retired') {
      return 'Không lưu được ảnh. Ảnh cũ vẫn giữ nguyên, bạn có thể thử lại ngay.';
    }
  }

  if (err.code === 'check_in_unavailable' && reason) {
    switch (reason) {
      case 'not_published':
        return 'Sự kiện chưa được công bố nên chưa mở cổng check-in.';
      case 'cancelled':
        return 'Sự kiện đã bị hủy nên không thể check-in.';
      case 'completed':
        return 'Sự kiện đã kết thúc nên cổng check-in đã đóng.';
      case 'not_open':
        return 'Chưa đến thời gian mở cổng check-in (mở 2 giờ trước khi bắt đầu).';
      case 'ended':
        return 'Sự kiện đã qua thời gian kết thúc nên cổng check-in đã đóng.';
      default:
        break;
    }
  }

  return null;
}

export const CHECK_IN_UNCERTAIN_RETRY_MESSAGE =
  'Chưa xác nhận kết quả. Thử lại cùng mã vé.';

export function isUncertainCheckInError(err: unknown): boolean {
  if (err instanceof DOMException && err.name === 'AbortError') {
    return true;
  }
  if (err instanceof ApiError) {
    return (
      err.status === 0 ||
      err.code === 'network_error' ||
      err.status === 408 ||
      err.code === 'http_408' ||
      err.status === 502 ||
      err.code === 'http_502' ||
      err.status === 504 ||
      err.code === 'http_504'
    );
  }
  return false;
}

export function getCheckInErrorMessage(err: unknown): string {
  if (isUncertainCheckInError(err)) {
    return CHECK_IN_UNCERTAIN_RETRY_MESSAGE;
  }
  const base = getFriendlyErrorMessage(err);
  if (
    err instanceof ApiError &&
    typeof err.retryAfterSeconds === 'number' &&
    Number.isFinite(err.retryAfterSeconds) &&
    err.retryAfterSeconds > 0
  ) {
    return `${base} Vui lòng thử lại sau ${err.retryAfterSeconds} giây.`;
  }
  return base;
}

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
            if (first.code && FALLBACK_VALIDATION_MESSAGES[first.code]) {
              return FALLBACK_VALIDATION_MESSAGES[first.code];
            }
          }
        }
      }
    }
    const contextual = getContextualErrorMessage(err);
    if (contextual) {
      return contextual;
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
        result[field] =
          ERROR_MESSAGES[first.code] ?? FALLBACK_VALIDATION_MESSAGES[first.code] ?? first.code;
      }
    } else if (typeof value === 'string') {
      result[field] = value;
    }
  }
  return result;
}

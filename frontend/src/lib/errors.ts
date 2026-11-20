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
  submission_not_approved:
    'Chỉ có thể xếp lịch phiên hoặc duyệt chia sẻ tài liệu cho đề xuất đã được phê duyệt.',
  submission_not_eligible_for_sharing:
    'Đề xuất không còn ở trạng thái cho phép thay đổi tùy chọn chia sẻ slide.',
  session_schedule_out_of_bounds:
    'Có phiên trình bày đã duyệt nằm ngoài khung thời gian mới của sự kiện. Vui lòng cập nhật lịch các phiên trước.',
  slide_file_required:
    'Cần có tệp slide đang hoạt động trước khi phê duyệt chia sẻ tài liệu.',
  slides_not_available: 'Tài liệu trình bày hiện chưa khả dụng để tải xuống.',
  at_least_one_field_required: 'Vui lòng cung cấp ít nhất một thông tin cần cập nhật.',
  session_time_pair_required:
    'Cần nhập đầy đủ cả giờ bắt đầu và giờ kết thúc phiên (hoặc để trống cả hai).',
  end_before_start: 'Giờ kết thúc phiên phải sau giờ bắt đầu phiên.',
  outside_event_window: 'Khung giờ phiên phải nằm trong thời gian diễn ra sự kiện.',
  out_of_range: 'Thứ tự hiển thị phải nằm trong khoảng từ 0 đến 10000.',
  invalid_status: 'Trạng thái lọc không hợp lệ.',
  invalid_notification_type: 'Loại thông báo lọc không hợp lệ.',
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
  invalid_outcome: 'Bộ lọc kết quả điểm danh không hợp lệ.',

  // Post-Event Feedback & Speaker Session Ratings (Feature 5)
  feedback_unavailable: 'Cổng đánh giá hiện chưa khả dụng cho sự kiện này.',
  announcement_ineligible:
    'Chỉ người tham dự đã xác nhận hoặc diễn giả đã duyệt mới có thể xem thông báo của sự kiện này.',
  announcement_unavailable:
    'Không thể gửi thông báo cho sự kiện ở trạng thái hiện tại.',
  announcement_rate_limited:
    'Bạn đã đạt giới hạn gửi thông báo cho sự kiện này. Vui lòng thử lại sau.',
  feedback_window_closed: 'Đã hết thời hạn gửi hoặc chỉnh sửa đánh giá cho sự kiện này.',
  feedback_ineligible:
    'Chỉ người tham dự đã được xác nhận chỗ mới có thể gửi đánh giá cho sự kiện này.',
  cannot_rate_own_session: 'Bạn không thể tự đánh giá phiên trình bày của chính mình.',
  attendance_required_for_feedback:
    'Bạn cần được ghi nhận check-in tại sự kiện để có thể gửi đánh giá.',
  invalid_scope: 'Phạm vi lọc đánh giá không hợp lệ.',
  invalid_rating: 'Mức sao lọc không hợp lệ (chọn từ 1 đến 5 sao).',

  // v1.10 Waitlist Fairness, Capacity Adjustment & Targeted Extra Slots
  approval_priority_violation:
    'Không thể duyệt vượt thứ tự ưu tiên khi còn ứng viên hợp lệ nộp sớm hơn đang chờ xét duyệt.',
  over_capacity_confirmation_required:
    'Số lượng đưa lên xét duyệt vượt quá số chỗ xem xét thường đang trống; cần xác nhận tường minh.',
  pending_backlog_limit_reached:
    'Số lượng đơn chờ duyệt chung đã chạm giới hạn tồn đọng tối đa của sự kiện.',
  capacity_exceeds_venue_limit:
    'Tổng sức chứa hiệu lực (gồm sức chứa thường và suất bổ sung) vượt quá trần sức chứa vật lý của địa điểm.',
  extra_slot_already_allocated:
    'Ứng viên này đã được cấp suất bổ sung đang hoạt động cho sự kiện.',
  extra_slot_ineligible_status:
    'Chỉ có thể cấp suất bổ sung cho bản ghi đang trong danh sách chờ hoặc đang chờ duyệt.',
  extra_slot_not_revocable:
    'Không thể thu hồi suất bổ sung vì phân bổ không còn ở trạng thái đang mở chờ duyệt.',
  invalid_lifecycle: 'Bộ lọc vòng đời không hợp lệ.',
  invalid_queue_category: 'Bộ lọc phân loại hàng đợi không hợp lệ.',

  // Wave 2: Event Banners, Email Change & Deactivation, Cloning, Roster CSV, Speaker Lifecycle, Ops, Audit & Manual Email
  concurrent_upload_in_progress:
    'Đang có một lần tải ảnh bìa sự kiện chưa hoàn tất. Vui lòng chờ giây lát và thử lại.',
  banner_upload_in_progress:
    'Đang có một lần tải ảnh bìa sự kiện chưa hoàn tất. Vui lòng chờ giây lát và thử lại.',
  precondition_failed:
    'Dữ liệu vừa được cập nhật ở nơi khác. Vui lòng làm mới trang để lấy phiên bản mới nhất trước khi thử lại.',
  banner_version_conflict:
    'Ảnh bìa sự kiện vừa được cập nhật ở nơi khác. Vui lòng làm mới dữ liệu sự kiện và thử lại.',
  banner_unavailable: 'Ảnh bìa sự kiện hiện không khả dụng trên hệ thống lưu trữ.',
  account_deactivated: 'Tài khoản đã được đóng.',
  cannot_deactivate_last_admin: 'Không thể đóng tài khoản của Admin hoạt động cuối cùng.',
  same_as_current: 'Email mới phải khác địa chỉ email hiện tại của bạn.',
  starts_in_past: 'Thời gian bắt đầu phải ở tương lai.',
  after_starts_at: 'Thời gian kết thúc phải sau thời gian bắt đầu.',
  timestamp_overflow: 'Mốc thời gian vượt giới hạn hỗ trợ của hệ thống.',
  invalid_include: 'Phạm vi xuất danh sách CSV không hợp lệ.',
  invalid_type: 'Loại người tham gia lọc không hợp lệ.',
  invalid_action: 'Loại hành động lọc không hợp lệ.',
  invalid_target_type: 'Loại đối tượng lọc không hợp lệ.',
  invalid_uuid: 'Định dạng mã định danh (UUID) không hợp lệ.',
  after_from: 'Mốc thời gian kết thúc phải sau hoặc bằng mốc thời gian bắt đầu.',
  file_integrity_mismatch:
    'Tệp tài liệu trên kho lưu trữ không còn khớp chữ ký toàn vẹn ban đầu. Vui lòng liên hệ Ban tổ chức hoặc tải lại tệp mới.',
  test_recipient_restricted:
    'Môi trường hiện tại chỉ cho phép gửi email thử nghiệm đến địa chỉ của Quản trị viên đang hoạt động.',
  user_not_active: 'Tài khoản người nhận hiện không ở trạng thái hoạt động.',
  invalid_mfa_code: 'Mã xác thực hai yếu tố hoặc mã khôi phục không đúng.',
  admin_mfa_enrollment_required:
    'Hệ thống yêu cầu Quản trị viên bật xác thực hai yếu tố (2FA) trước khi truy cập khu vực quản trị.',
  mfa_already_enabled: 'Xác thực hai yếu tố (2FA) đã được bật trên tài khoản này.',
  mfa_not_enabled: 'Tài khoản hiện chưa bật xác thực hai yếu tố (2FA).',
  mfa_setup_required: 'Chưa có phiên thiết lập 2FA đang chờ xác nhận. Vui lòng tạo mã QR mới.',
  mfa_setup_expired: 'Phiên thiết lập 2FA đã hết hạn. Vui lòng tạo mã QR mới.',
  caller_mfa_required_first:
    'Bạn cần bật xác thực hai yếu tố (2FA) cho tài khoản của chính mình trước khi bắt buộc chính sách này cho Quản trị viên.',
  last_mfa_admin_protected:
    'Không thể tắt 2FA hoặc hạ quyền của Quản trị viên cuối cùng đang bật 2FA khi chính sách bắt buộc 2FA cho Admin đang bật.',
  invalid_totp_code: 'Mã xác thực phải gồm đúng 6 chữ số.',
  invalid_recovery_code: 'Mã khôi phục không hợp lệ.',
  mfa_factor_required: 'Vui lòng nhập mã xác thực 6 chữ số hoặc một mã khôi phục.',
  invalid_mfa_challenge_token: 'Phiên xác thực hai yếu tố không hợp lệ hoặc đã hết hạn.',
  already_verified: 'Tài khoản này đã xác nhận email trước đó.',
  user_email_not_verified:
    'Người nhận chưa xác nhận địa chỉ email nên chưa đủ điều kiện nhận loại email này.',
  email_ownership_already_proven: 'Người dùng này đã xác minh quyền sở hữu hộp thư trước đó.',
  email_ownership_unproven:
    'Chính sách hiện hành yêu cầu người nhận phải xác minh quyền sở hữu hộp thư trước khi gửi loại email này.',
  recipient_opted_out: 'Người nhận đã từ chối nhận thông báo sự kiện mới qua email.',
  event_status_mismatch: 'Trạng thái hiện tại của sự kiện không phù hợp với loại email đã chọn.',
  event_already_started: 'Sự kiện đã bắt đầu nên không thể gửi loại thông báo này.',
  participation_not_found: 'Người dùng chưa có bản ghi tham gia phù hợp cho sự kiện này.',
  participation_status_mismatch:
    'Trạng thái đăng ký hoặc đề xuất của người nhận không khớp với loại email đã chọn.',
  fallback_not_unavailable: 'Bản ghi dự phòng của diễn giả không ở trạng thái không khả dụng.',
  email_already_in_flight: 'Email này đang nằm trong hàng đợi hoặc đang được gửi.',
  outbox_already_in_flight: 'Đợt gửi thông báo sự kiện này đang nằm trong hàng đợi xử lý.',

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
  url: 'Liên kết URL không hợp lệ.',
  https_required: 'Liên kết phải sử dụng giao thức https://.',
};

export function readErrorNumber(
  errors: Record<string, unknown> | undefined,
  key: string,
): number | null {
  if (!errors) return null;
  const raw = errors[key];
  if (typeof raw === 'number' && Number.isFinite(raw)) return raw;
  if (typeof raw === 'string' && raw.trim() !== '') {
    const parsed = Number(raw);
    if (Number.isFinite(parsed)) return parsed;
  }
  if (Array.isArray(raw) && raw.length > 0) {
    const first = raw[0] as Partial<FieldValidationError> | undefined;
    if (typeof first?.code === 'string' && first.code.trim() !== '') {
      const parsed = Number(first.code);
      if (Number.isFinite(parsed)) return parsed;
    }
  }
  return null;
}

function getContextualErrorMessage(err: ApiError): string | null {
  const reason =
    err.errors && typeof err.errors.reason === 'string' ? err.errors.reason : null;

  if (err.code === 'event_not_open_for_registration' && reason) {
    switch (reason) {
      case 'started':
        return 'Sự kiện đã bắt đầu nên không thể thực hiện thao tác phê duyệt hoặc điều chỉnh sức chứa.';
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
      case 'started':
        return 'Sự kiện đã bắt đầu nên không thể thực hiện thao tác này.';
      case 'cancelled':
        return 'Sự kiện đã bị hủy.';
      case 'completed':
        return 'Sự kiện đã kết thúc.';
      default:
        break;
    }
  }

  if (err.code === 'rate_limited' || err.code === 'too_many_requests') {
    const secs =
      readErrorNumber(err.errors, 'retry_after_seconds') ??
      (typeof err.retryAfterSeconds === 'number' && Number.isFinite(err.retryAfterSeconds)
        ? err.retryAfterSeconds
        : null);
    if (secs !== null && secs > 0) {
      return `Bạn thao tác quá nhanh. Vui lòng thử lại sau ${secs} giây.`;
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

  if (err.code === 'session_schedule_out_of_bounds') {
    const count =
      err.errors && typeof err.errors.out_of_bounds_count === 'number'
        ? err.errors.out_of_bounds_count
        : null;
    if (count !== null && count > 0) {
      return `Có ${count} phiên trình bày đã duyệt nằm ngoài khung thời gian mới của sự kiện. Vui lòng cập nhật lịch các phiên trước.`;
    }
  }

  if (err.code === 'slides_not_available' && reason) {
    switch (reason) {
      case 'event_cancelled':
      case 'cancelled':
        return 'Sự kiện đã bị hủy nên tài liệu trình bày không khả dụng.';
      case 'event_not_started':
      case 'not_started':
        return 'Tài liệu trình bày chỉ mở tải xuống sau khi sự kiện bắt đầu.';
      case 'not_shared':
        return 'Tài liệu trình bày của phiên này hiện chưa được chia sẻ công khai.';
      default:
        break;
    }
  }

  if (err.code === 'feedback_unavailable' && reason) {
    switch (reason) {
      case 'event_cancelled':
      case 'cancelled':
        return 'Sự kiện đã bị hủy nên không nhận đánh giá.';
      case 'event_not_ended':
      case 'not_ended':
        return 'Sự kiện chưa kết thúc nên chưa mở cổng đánh giá.';
      default:
        break;
    }
  }

  if (err.code === 'announcement_unavailable' && reason) {
    switch (reason) {
      case 'feature_disabled':
        return 'Tính năng gửi thông báo sự kiện hiện đang tạm tắt.';
      case 'event_cancelled':
        return 'Không thể gửi thông báo cho sự kiện đã hủy.';
      case 'event_not_published':
        return 'Chỉ có thể gửi thông báo sau khi sự kiện được công bố.';
      default:
        break;
    }
  }

  if (err.code === 'announcement_rate_limited' && err.errors) {
    const retryAfter = readErrorNumber(err.errors, 'retry_after_seconds');
    const limit = readErrorNumber(err.errors, 'limit');
    if (reason === 'window_cap' && limit !== null && retryAfter !== null) {
      return `Sự kiện đã đạt tối đa ${limit} thông báo trong 24 giờ. Vui lòng thử lại sau ${retryAfter} giây.`;
    }
    if (retryAfter !== null) {
      return `Bạn vừa gửi thông báo cho sự kiện này. Vui lòng chờ ${retryAfter} giây trước khi gửi tiếp.`;
    }
  }

  if (err.code === 'approval_priority_violation' && err.errors) {
    const rank = readErrorNumber(err.errors, 'priority_rank');
    const ahead = readErrorNumber(err.errors, 'ahead_count');
    if (rank !== null && ahead !== null && ahead > 0) {
      return `Ứng viên này đang xếp hạng #${rank} (còn ${ahead} ứng viên hợp lệ nộp sớm hơn phía trước). Cần xác nhận duyệt vượt thứ tự ưu tiên kèm lý do.`;
    }
  }

  if (err.code === 'over_capacity_confirmation_required' && err.errors) {
    const cand = readErrorNumber(err.errors, 'candidate_promote_count');
    const open = readErrorNumber(err.errors, 'open_general_review_slots');
    const over = readErrorNumber(err.errors, 'over_capacity_count') ?? (cand !== null && open !== null ? Math.max(1, cand - open) : null);
    if (cand !== null && open !== null && over !== null) {
      return `Đang yêu cầu chuyển ${cand} người lên chờ duyệt nhưng hiện chỉ còn ${open} chỗ xem xét thường trống (vượt ${over} đơn). Vui lòng xác nhận rõ ràng nếu muốn tiếp tục.`;
    }
  }

  if (err.code === 'pending_backlog_limit_reached' && err.errors) {
    const maxAdd = readErrorNumber(err.errors, 'max_allowed_additional');
    if (maxAdd !== null) {
      return maxAdd > 0
        ? `Số lượng vượt trần tồn đọng đơn chờ duyệt của sự kiện (chỉ có thể chuyển thêm tối đa ${maxAdd} đơn).`
        : 'Sự kiện đã chạm trần tối đa số đơn chờ duyệt tồn đọng. Hãy xét duyệt các đơn hiện tại trước khi chuyển thêm.';
    }
    const cap = readErrorNumber(err.errors, 'effective_pending_cap');
    if (cap !== null) {
      return `Số lượng đơn chờ duyệt chung vượt trần tồn đọng tối đa (${cap} đơn) của sự kiện.`;
    }
  }

  if (err.code === 'capacity_exceeds_venue_limit' && err.errors) {
    const limit =
      readErrorNumber(err.errors, 'venue_capacity_limit') ??
      readErrorNumber(err.errors, 'effective_venue_limit');
    const eff = readErrorNumber(err.errors, 'effective_capacity');
    if (limit !== null && eff !== null) {
      return `Tổng sức chứa hiệu lực (${eff}) vượt trần sức chứa địa điểm (${limit}).`;
    }
    if (limit !== null) {
      return `Sức chứa vượt quá trần sức chứa vật lý của địa điểm (${limit}).`;
    }
  }

  if (err.code === 'capacity_below_registrations' && err.errors) {
    const gen = readErrorNumber(err.errors, 'general_registered_count');
    if (gen !== null) {
      return `Sức chứa thường không được thấp hơn số người tham dự thường đã được xác nhận (${gen}).`;
    }
  }

  if (err.code === 'extra_slot_not_revocable' && err.errors) {
    const current =
      typeof err.errors.current_status === 'string' ? err.errors.current_status : null;
    if (current === 'consumed') {
      return 'Suất bổ sung đã được tiêu thụ để xác nhận tham dự nên không thể thu hồi.';
    }
    if (current === 'expired') {
      return 'Suất bổ sung đã hết hạn khi sự kiện kết thúc nên không thể thu hồi.';
    }
    if (current === 'revoked') {
      return 'Suất bổ sung này đã được thu hồi trước đó.';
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
      for (const [field, value] of Object.entries(err.errors)) {
        if (Array.isArray(value) && value.length > 0) {
          const first = value[0] as Partial<FieldValidationError> | string;
          if (typeof first === 'object' && first) {
            if (
              (field === 'overall_rating' || field === 'rating') &&
              (first.code === 'out_of_range' || first.code === 'range')
            ) {
              return 'Vui lòng chọn mức đánh giá từ 1 đến 5 sao.';
            }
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
    if (err.code === 'event_full' && err.errors) {
      const seatsRemaining = Number(err.errors.seats_remaining);
      const requestedCount = Number(err.errors.requested_count);
      if (Number.isFinite(seatsRemaining) && Number.isFinite(requestedCount)) {
        return `Sự kiện chỉ còn ${seatsRemaining} chỗ trống nhưng bạn đang chọn duyệt ${requestedCount} đơn.`;
      }
    }
    if (
      err.code === 'invalid_state_transition' &&
      err.errors &&
      Array.isArray(err.errors.conflicting_registrations)
    ) {
      const count = err.errors.conflicting_registrations.length;
      if (count > 0) {
        return `${count} đơn trong danh sách không còn ở trạng thái phù hợp cho thao tác hàng loạt. Dữ liệu sẽ được làm mới.`;
      }
    }
    if (
      err.code === 'applicant_not_active' &&
      err.errors &&
      Array.isArray(err.errors.registration_ids)
    ) {
      const count = err.errors.registration_ids.length;
      if (count > 0) {
        return `${count} tài khoản trong danh sách đang bị tạm khóa hoặc ngừng hoạt động.`;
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
      } else if (
        first &&
        (field === 'overall_rating' || field === 'rating') &&
        (first.code === 'out_of_range' || first.code === 'range')
      ) {
        result[field] = 'Vui lòng chọn mức đánh giá từ 1 đến 5 sao.';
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

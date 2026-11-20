import type { ManualEmailType } from '../../../types/api';

type EmailCatalogGroup = 'auth' | 'event' | 'participation' | 'system';

export interface ManualEmailTypeSpec {
  value: ManualEmailType;
  group: EmailCatalogGroup;
  label: string;
  precondition: string;
  requiresEvent: boolean;
  supportsAudience: boolean;
  previewOnly?: boolean;
  optionalSubmission?: boolean;
  hasDecisionVariant?: boolean;
  hasFallbackVariant?: boolean;
  hasLocationVariant?: boolean;
  hasTopicVariant?: boolean;
  hasOutcomeVariant?: boolean;
}

export const MANUAL_EMAIL_CATALOG: readonly ManualEmailTypeSpec[] = [
  // 1. Tài khoản & Xác thực (5)
  {
    value: 'verification',
    group: 'auth',
    label: 'Xác minh email đăng ký (verification)',
    precondition:
      'Yêu cầu CSDL: Tài khoản đang hoạt động (active) và chưa xác minh email (email_verified_at IS NULL). Chịu giới hạn tần suất gửi lại.',
    requiresEvent: false,
    supportsAudience: false,
  },
  {
    value: 'password_reset',
    group: 'auth',
    label: 'Đặt lại mật khẩu (password_reset)',
    precondition:
      'Yêu cầu CSDL: Tài khoản đang hoạt động (active), đã xác minh email và đã chứng minh sở hữu hộp thư nếu chính sách bảo mật yêu cầu.',
    requiresEvent: false,
    supportsAudience: false,
  },
  {
    value: 'email_ownership',
    group: 'auth',
    label: 'Chứng minh sở hữu hộp thư (email_ownership)',
    precondition:
      'Yêu cầu CSDL: Tài khoản đang hoạt động (active), đã xác minh email ban đầu và chưa chứng minh sở hữu hộp thư.',
    requiresEvent: false,
    supportsAudience: false,
  },
  {
    value: 'email_change_confirm',
    group: 'auth',
    label: 'Xác nhận đổi địa chỉ email (email_change_confirm)',
    precondition:
      'Yêu cầu CSDL: Tài khoản đang hoạt động (active), đã xác minh email ban đầu và đang có yêu cầu đổi email chờ xác nhận (pending_email IS NOT NULL).',
    requiresEvent: false,
    supportsAudience: false,
  },
  {
    value: 'email_change_notice',
    group: 'auth',
    label: 'Cảnh báo đổi email tới hộp thư cũ (email_change_notice)',
    precondition:
      'Yêu cầu CSDL: Tài khoản đang hoạt động (active), đã xác minh email ban đầu và đang có yêu cầu đổi email chờ xác nhận (pending_email IS NOT NULL).',
    requiresEvent: false,
    supportsAudience: false,
  },
  // 2. Sự kiện chung (4)
  {
    value: 'event_published',
    group: 'event',
    label: 'Công bố sự kiện mới (event_published)',
    precondition:
      'Yêu cầu CSDL: Sự kiện đang công bố (published). Nếu gửi một người nhận, tài khoản phải bật nhận email thông báo sự kiện (email_enabled = true).',
    requiresEvent: true,
    supportsAudience: true,
    hasLocationVariant: true,
  },
  {
    value: 'event_cancelled',
    group: 'event',
    label: 'Thông báo hủy sự kiện (event_cancelled)',
    precondition:
      'Yêu cầu CSDL: Sự kiện đã bị hủy (cancelled). Người nhận phải có lượt tham gia hợp lệ (registered/approved/pending/waitlisted).',
    requiresEvent: true,
    supportsAudience: true,
    hasLocationVariant: true,
  },
  {
    value: 'event_schedule_changed',
    group: 'event',
    label: 'Thông báo thay đổi lịch (event_schedule_changed)',
    precondition:
      'Yêu cầu CSDL: Sự kiện đang công bố (published) và chưa bắt đầu. Người nhận là người tham dự đã xác nhận hoặc diễn giả đã duyệt.',
    requiresEvent: true,
    supportsAudience: true,
    hasLocationVariant: true,
  },
  {
    value: 'event_reminder_24h',
    group: 'event',
    label: 'Nhắc lịch trước 24 giờ (event_reminder_24h)',
    precondition:
      'Yêu cầu CSDL: Sự kiện đang công bố (published) và chưa bắt đầu. Người nhận là người tham dự đã xác nhận hoặc diễn giả đã duyệt.',
    requiresEvent: true,
    supportsAudience: true,
    hasLocationVariant: true,
  },
  // 3. Đăng ký / Waitlist / Diễn giả (7)
  {
    value: 'attendee_application_received',
    group: 'participation',
    label: 'Tiếp nhận đơn đăng ký tham dự (attendee_application_received)',
    precondition:
      'Yêu cầu CSDL: Sự kiện đang công bố; người nhận có đơn đăng ký tham dự ở trạng thái chờ duyệt (pending) chưa được đôn từ danh sách chờ.',
    requiresEvent: true,
    supportsAudience: false,
    hasFallbackVariant: true,
    hasLocationVariant: true,
  },
  {
    value: 'attendee_application_reviewed',
    group: 'participation',
    label: 'Kết quả xét duyệt tham dự (attendee_application_reviewed)',
    precondition:
      'Yêu cầu CSDL: Sự kiện đang công bố; người nhận có đăng ký đã duyệt (registered) hoặc bị từ chối (rejected). Quyết định trong email lấy từ CSDL.',
    requiresEvent: true,
    supportsAudience: false,
    hasDecisionVariant: true,
    hasFallbackVariant: true,
    hasLocationVariant: true,
  },
  {
    value: 'waitlist_joined',
    group: 'participation',
    label: 'Xác nhận vào danh sách chờ (waitlist_joined)',
    precondition:
      'Yêu cầu CSDL: Sự kiện đang công bố; người nhận đang ở trạng thái danh sách chờ (waitlisted).',
    requiresEvent: true,
    supportsAudience: false,
    hasLocationVariant: true,
  },
  {
    value: 'waitlist_promoted',
    group: 'participation',
    label: 'Thông báo được đôn từ danh sách chờ (waitlist_promoted)',
    precondition:
      'Yêu cầu CSDL: Sự kiện đang công bố; người nhận có đơn chờ duyệt (pending) được đôn từ danh sách chờ (promoted_at IS NOT NULL).',
    requiresEvent: true,
    supportsAudience: false,
    hasLocationVariant: true,
  },
  {
    value: 'speaker_fallback_unavailable',
    group: 'participation',
    label: 'Suất tham dự dự phòng không khả dụng (speaker_fallback_unavailable)',
    precondition:
      'Yêu cầu CSDL: Diễn giả có bản ghi dự phòng (speaker_submission_fallbacks) ở trạng thái unavailable kèm lý do kết quả.',
    requiresEvent: true,
    supportsAudience: false,
    optionalSubmission: true,
    hasLocationVariant: true,
    hasTopicVariant: true,
    hasOutcomeVariant: true,
  },
  {
    value: 'speaker_submission_received',
    group: 'participation',
    label: 'Tiếp nhận đề xuất diễn giả (speaker_submission_received)',
    precondition:
      'Yêu cầu CSDL: Sự kiện đang công bố; người nhận có đề xuất diễn giả đang chờ duyệt (pending).',
    requiresEvent: true,
    supportsAudience: false,
    optionalSubmission: true,
    hasLocationVariant: true,
    hasTopicVariant: true,
  },
  {
    value: 'speaker_submission_reviewed',
    group: 'participation',
    label: 'Kết quả xét duyệt đề xuất diễn giả (speaker_submission_reviewed)',
    precondition:
      'Yêu cầu CSDL: Sự kiện đang công bố; người nhận có đề xuất diễn giả đã được duyệt (approved) hoặc bị từ chối (rejected).',
    requiresEvent: true,
    supportsAudience: false,
    optionalSubmission: true,
    hasDecisionVariant: true,
    hasLocationVariant: true,
    hasTopicVariant: true,
  },
  {
    value: 'speaker_submission_revision_requested',
    group: 'participation',
    label: 'Yêu cầu chỉnh sửa đề xuất diễn giả (speaker_submission_revision_requested)',
    precondition:
      'Yêu cầu CSDL: Sự kiện đang công bố; người nhận có đề xuất diễn giả đang ở trạng thái cần chỉnh sửa (revision_requested).',
    requiresEvent: true,
    supportsAudience: false,
    optionalSubmission: true,
    hasTopicVariant: true,
  },
  {
    value: 'speaker_submission_revoked',
    group: 'participation',
    label: 'Thông báo thu hồi bài trình bày (speaker_submission_revoked)',
    precondition:
      'Yêu cầu CSDL: Sự kiện đang công bố; người nhận có đề xuất diễn giả đã bị thu hồi (revoked).',
    requiresEvent: true,
    supportsAudience: false,
    optionalSubmission: true,
    hasTopicVariant: true,
  },
  // 4. Thông báo hệ thống tự động (2 — chỉ xem trước / gửi thử)
  {
    value: 'extra_slot_allocated',
    group: 'system',
    label: 'Cấp suất xét duyệt bổ sung (extra_slot_allocated)',
    precondition:
      'Email do hệ thống tự động gửi khi quản trị viên cấp suất bổ sung đích danh; chỉ hỗ trợ xem trước và gửi thử.',
    requiresEvent: true,
    supportsAudience: false,
    previewOnly: true,
  },
  {
    value: 'admin_stalled_pending_alert',
    group: 'system',
    label: 'Cảnh báo đơn chờ duyệt quá hạn (admin_stalled_pending_alert)',
    precondition:
      'Email do tác vụ định kỳ tự động gửi tới quản trị viên khi có đơn chờ vượt ngưỡng; chỉ hỗ trợ xem trước và gửi thử.',
    requiresEvent: true,
    supportsAudience: false,
    previewOnly: true,
  },
];

export const AUTH_SPECS = MANUAL_EMAIL_CATALOG.filter((s) => s.group === 'auth');
export const EVENT_SPECS = MANUAL_EMAIL_CATALOG.filter((s) => s.group === 'event');
export const PARTICIPATION_SPECS = MANUAL_EMAIL_CATALOG.filter((s) => s.group === 'participation');
export const SYSTEM_SPECS = MANUAL_EMAIL_CATALOG.filter((s) => s.group === 'system');

export function getSpec(emailType: ManualEmailType): ManualEmailTypeSpec {
  return (
    MANUAL_EMAIL_CATALOG.find((item) => item.value === emailType) ?? MANUAL_EMAIL_CATALOG[0]
  );
}

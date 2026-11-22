import { useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { Eye, MailCheck, Search, Send, X } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { Field, SelectField, TextInput } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import { useSafeAuthUser } from './useSafeAuthUser';
import { useI18n } from '../../i18n/I18nContext';
import {
  ApiError,
  apiFetch,
  dispatchAdminManualEmail,
  previewAdminEmail,
  sendAdminTestEmail,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { hasMinSearchTermLength } from '../../lib/search';
import { validateEmail } from '../../lib/validation';
import type {
  AdminEventSummaryView,
  AdminUserView,
  EmailPreviewPayload,
  EmailPreviewView,
  EventStatus,
  ListResponse,
  LocationType,
  ManualDispatchPayload,
  ManualDispatchResponse,
  ManualEmailType,
} from '../../types/api';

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

// eslint-disable-next-line react-refresh/only-export-components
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
  // 4. Thông báo hệ thống tự động (3 — chỉ xem trước / gửi thử)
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
  {
    value: 'event_announcement',
    group: 'system',
    label: 'Thông báo ban tổ chức (event_announcement)',
    precondition:
      'Email phát từ mục Thông báo của sự kiện (API-102); ở đây chỉ hỗ trợ xem trước và gửi thử.',
    requiresEvent: true,
    supportsAudience: false,
    previewOnly: true,
    hasLocationVariant: true,
  },
];

const AUTH_SPECS = MANUAL_EMAIL_CATALOG.filter((s) => s.group === 'auth');
const EVENT_SPECS = MANUAL_EMAIL_CATALOG.filter((s) => s.group === 'event');
const PARTICIPATION_SPECS = MANUAL_EMAIL_CATALOG.filter((s) => s.group === 'participation');
const SYSTEM_SPECS = MANUAL_EMAIL_CATALOG.filter((s) => s.group === 'system');

function getSpec(emailType: ManualEmailType): ManualEmailTypeSpec {
  return (
    MANUAL_EMAIL_CATALOG.find((item) => item.value === emailType) ?? MANUAL_EMAIL_CATALOG[0]
  );
}

export interface ManualEmailUserSeed {
  id: string;
  name: string;
  email: string;
}

export interface ManualEmailEventSeed {
  id: string;
  title: string;
  status?: EventStatus | string;
}

export interface ManualEmailModalProps {
  open: boolean;
  onClose: () => void;
  onDispatched?: (response: ManualDispatchResponse) => void;
  initialUser?: ManualEmailUserSeed | null;
  initialEvent?: ManualEmailEventSeed | null;
  initialEmailType?: ManualEmailType;
}

function EmailTypeOptgroups({ includePreviewOnly = false }: { includePreviewOnly?: boolean }) {
  const { t } = useI18n();
  return (
    <>
      <optgroup
        label={t('admin.notifications.manual.groupAuthLabel', { count: AUTH_SPECS.length })}
      >
        {AUTH_SPECS.map((item) => (
          <option key={item.value} value={item.value}>
            {t(`admin.notifications.manual.catalog.${item.value}.label`)}
          </option>
        ))}
      </optgroup>
      <optgroup
        label={t('admin.notifications.manual.groupEventLabel', { count: EVENT_SPECS.length })}
      >
        {EVENT_SPECS.map((item) => (
          <option key={item.value} value={item.value}>
            {t(`admin.notifications.manual.catalog.${item.value}.label`)}
          </option>
        ))}
      </optgroup>
      <optgroup
        label={t('admin.notifications.manual.groupParticipationLabel', {
          count: PARTICIPATION_SPECS.length,
        })}
      >
        {PARTICIPATION_SPECS.map((item) => (
          <option key={item.value} value={item.value}>
            {t(`admin.notifications.manual.catalog.${item.value}.label`)}
          </option>
        ))}
      </optgroup>
      {includePreviewOnly ? (
        <optgroup
          label={t('admin.notifications.manual.groupSystemLabel', { count: SYSTEM_SPECS.length })}
        >
          {SYSTEM_SPECS.map((item) => (
            <option key={item.value} value={item.value}>
              {t(`admin.notifications.manual.catalog.${item.value}.label`)}
            </option>
          ))}
        </optgroup>
      ) : null}
    </>
  );
}

interface SearchableEntityPickerProps<T extends { id: string }> {
  id: string;
  label: string;
  searchPlaceholder: string;
  emptyHint: string;
  selected: T | null;
  onSelect: (item: T | null) => void;
  fetchItems: (query: string | undefined, signal: AbortSignal) => Promise<T[]>;
  renderTitle: (item: T) => string;
  renderSubtitle: (item: T) => string;
  required?: boolean;
  error?: string;
  inputRef?: React.RefObject<HTMLInputElement | null>;
}

function SearchableEntityPicker<T extends { id: string }>({
  id,
  label,
  searchPlaceholder,
  emptyHint,
  selected,
  onSelect,
  fetchItems,
  renderTitle,
  renderSubtitle,
  required,
  error,
  inputRef,
}: SearchableEntityPickerProps<T>) {
  const { t } = useI18n();
  const [queryText, setQueryText] = useState('');
  const [results, setResults] = useState<T[]>([]);
  const [searching, setSearching] = useState(false);
  const [dropdownOpen, setDropdownOpen] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
  const listboxId = useId();

  useEffect(() => {
    if (selected || !dropdownOpen) return;
    const trimmed = queryText.trim();
    if (trimmed.length > 0 && !hasMinSearchTermLength(trimmed)) {
      return;
    }

    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      setSearching(true);
      setSearchError(null);
      fetchItems(trimmed.length > 0 ? trimmed : undefined, controller.signal)
        .then((items) => {
          if (!controller.signal.aborted) {
            setResults(items);
          }
        })
        .catch((err) => {
          if (err instanceof ApiError && err.status === 0) return;
          if (!controller.signal.aborted) {
            setSearchError(getFriendlyErrorMessage(err));
          }
        })
        .finally(() => {
          if (!controller.signal.aborted) {
            setSearching(false);
          }
        });
    }, 220);

    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [dropdownOpen, fetchItems, queryText, selected]);

  const trimmedLen = queryText.trim().length;

  return (
    <div className="field">
      <label className="field-label" htmlFor={id}>
        {label}
        {required ? <span aria-hidden="true"> *</span> : null}
      </label>

      {selected ? (
        <div className="invariant-row">
          <div>
            <div className="font-semibold text-sm">{renderTitle(selected)}</div>
            <div className="text-xs text-subtle">{renderSubtitle(selected)}</div>
          </div>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => {
              onSelect(null);
              setDropdownOpen(true);
            }}
          >
            <X size={13} aria-hidden="true" />
            {t('admin.notifications.manual.changeSelectionBtn')}
          </Button>
        </div>
      ) : (
        <div>
          <div className="search-field-wrap">
            <Search size={15} className="search-field-icon" aria-hidden="true" />
            <input
              ref={inputRef}
              id={id}
              type="search"
              className={`input input-with-search-icon ${error ? 'input-error' : ''}`.trim()}
              placeholder={searchPlaceholder}
              value={queryText}
              aria-invalid={Boolean(error) || undefined}
              aria-describedby={error ? `${id}-error` : undefined}
              onFocus={() => setDropdownOpen(true)}
              onChange={(e) => {
                setQueryText(e.target.value);
                setDropdownOpen(true);
              }}
            />
          </div>

          {dropdownOpen ? (
            <div
              id={listboxId}
              className="picker-dropdown"
              role="listbox"
              aria-label={t('admin.notifications.manual.pickerResultsAria', {
                label: label.toLowerCase(),
              })}
            >
              {trimmedLen > 0 && trimmedLen < 2 ? (
                <div className="p-3 text-xs text-subtle">
                  {t('admin.notifications.manual.pickerMinCharsHint')}
                </div>
              ) : searching ? (
                <div className="p-3 text-xs text-subtle">
                  {t('admin.notifications.manual.searchingText')}
                </div>
              ) : searchError ? (
                <div className="p-3 text-xs text-destructive">{searchError}</div>
              ) : results.length === 0 ? (
                <div className="p-3 text-xs text-subtle">{emptyHint}</div>
              ) : (
                results.map((item) => (
                  <button
                    key={item.id}
                    type="button"
                    role="option"
                    aria-selected={false}
                    className="picker-option"
                    onClick={() => {
                      onSelect(item);
                      setQueryText('');
                      setDropdownOpen(false);
                    }}
                  >
                    <span className="text-sm font-medium">{renderTitle(item)}</span>
                    <span className="text-xs text-subtle">{renderSubtitle(item)}</span>
                  </button>
                ))
              )}
            </div>
          ) : null}
        </div>
      )}

      {error ? (
        <span id={`${id}-error`} className="field-error" role="alert">
          {error}
        </span>
      ) : null}
    </div>
  );
}

function formatDispatchSuccessMessage(
  res: ManualDispatchResponse,
  t: ReturnType<typeof useI18n>['t'],
): string {
  if (res.kind === 'auth_queued') {
    const label = t(`admin.notifications.manual.catalog.${res.email_type as ManualEmailType}.label`);
    return t('admin.notifications.manual.dispatchQueuedAuth', {
      label,
      email: res.recipient_email_masked,
    });
  }
  if (res.kind === 'notification_queued') {
    return t('admin.notifications.manual.dispatchQueuedNotif', {
      email: res.email.recipient_email,
      status: res.email.status,
    });
  }
  return t('admin.notifications.manual.dispatchQueuedOutbox', {
    status: res.outbox_status,
  });
}

function ManualEmailModalInner({
  onClose,
  onDispatched,
  initialUser = null,
  initialEvent = null,
  initialEmailType,
}: Omit<ManualEmailModalProps, 'open'>) {
  const { t } = useI18n();
  const currentUser = useSafeAuthUser();
  const baseId = useId();

  const defaultEmailType: ManualEmailType =
    initialEmailType ??
    (initialUser && !initialEvent ? 'verification' : 'event_reminder_24h');

  const [activeMode, setActiveMode] = useState<'operational' | 'preview'>('operational');

  // --- Tab 1: Operational dispatch state ---
  const [opEmailType, setOpEmailType] = useState<ManualEmailType>(defaultEmailType);
  const [opScope, setOpScope] = useState<'single_user' | 'event_audience'>(() => {
    const spec = getSpec(defaultEmailType);
    if (spec.supportsAudience && initialEvent && !initialUser) return 'event_audience';
    return 'single_user';
  });
  const [selectedUser, setSelectedUser] = useState<ManualEmailUserSeed | null>(initialUser);
  const [selectedEvent, setSelectedEvent] = useState<ManualEmailEventSeed | null>(initialEvent);
  const [submissionId, setSubmissionId] = useState('');
  const [opUserError, setOpUserError] = useState<string | null>(null);
  const [opEventError, setOpEventError] = useState<string | null>(null);
  const [dispatching, setDispatching] = useState(false);
  const [dispatchError, setDispatchError] = useState<string | null>(null);
  const [dispatchSuccess, setDispatchSuccess] = useState<string | null>(null);

  const userPickerInputRef = useRef<HTMLInputElement | null>(null);
  const eventPickerInputRef = useRef<HTMLInputElement | null>(null);

  // --- Tab 2: Preview & Test-send state ---
  const [previewEmailType, setPreviewEmailType] = useState<ManualEmailType>(defaultEmailType);
  const [previewRecipientName, setPreviewRecipientName] = useState(
    () => initialUser?.name ?? t('admin.notifications.manual.previewRecipientPlaceholder'),
  );
  const [previewEvent, setPreviewEvent] = useState<ManualEmailEventSeed | null>(initialEvent);
  const [variantDecision, setVariantDecision] = useState<'approved' | 'rejected'>('approved');
  const [variantFallbackSource, setVariantFallbackSource] = useState(false);
  const [variantLocationType, setVariantLocationType] = useState<LocationType>('hybrid');
  const [variantTopicTitle, setVariantTopicTitle] = useState(
    () => t('admin.notifications.manual.defaultSampleTopic'),
  );
  const [variantOutcomeReason, setVariantOutcomeReason] = useState('event_started');

  const [previewTab, setPreviewTab] = useState<'text' | 'html'>('text');
  const [previewResult, setPreviewResult] = useState<EmailPreviewView | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [previewError, setPreviewError] = useState<string | null>(null);

  const [testToEmail, setTestToEmail] = useState(() => currentUser?.email ?? '');
  const [testEmailError, setTestEmailError] = useState<string | null>(null);
  const [testSending, setTestSending] = useState(false);
  const [testSendSuccess, setTestSendSuccess] = useState<string | null>(null);
  const [testSendError, setTestSendError] = useState<string | null>(null);
  const testEmailRef = useRef<HTMLInputElement | null>(null);

  const opSpec = getSpec(opEmailType);
  const previewSpec = getSpec(previewEmailType);
  const needsUserForOp =
    !opSpec.requiresEvent || !opSpec.supportsAudience || opScope === 'single_user';

  const fetchUsers = async (query: string | undefined, signal: AbortSignal) => {
    const res = await apiFetch<ListResponse<AdminUserView>>('/api/v1/admin/users', {
      query: { q: query, page_size: 8 },
      signal,
    });
    return res.data.map((u) => ({ id: u.id, name: u.name, email: u.email }));
  };

  const fetchEvents = async (query: string | undefined, signal: AbortSignal) => {
    const res = await apiFetch<ListResponse<AdminEventSummaryView>>('/api/v1/admin/events', {
      query: { q: query, page_size: 8, sort: '-starts_at' },
      signal,
    });
    return res.data.map((ev) => ({ id: ev.id, title: ev.title, status: ev.status }));
  };

  const handleOpTypeChange = (nextType: ManualEmailType) => {
    setOpEmailType(nextType);
    const nextSpec = getSpec(nextType);
    if (!nextSpec.supportsAudience) {
      setOpScope('single_user');
    }
    setOpUserError(null);
    setOpEventError(null);
    setDispatchError(null);
    setDispatchSuccess(null);
  };

  const handleOperationalSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setOpUserError(null);
    setOpEventError(null);
    setDispatchError(null);
    setDispatchSuccess(null);

    let firstInvalid: 'event' | 'user' | null = null;

    if (opSpec.requiresEvent && !selectedEvent) {
      setOpEventError(t('admin.notifications.manual.errNeedEvent'));
      firstInvalid = 'event';
    }
    if (needsUserForOp && !selectedUser) {
      setOpUserError(t('admin.notifications.manual.errNeedUser'));
      if (!firstInvalid) firstInvalid = 'user';
    }

    if (firstInvalid === 'event') {
      eventPickerInputRef.current?.focus();
      return;
    }
    if (firstInvalid === 'user') {
      userPickerInputRef.current?.focus();
      return;
    }

    const payload: ManualDispatchPayload = {
      email_type: opEmailType,
      scope: opSpec.supportsAudience ? opScope : 'single_user',
      event_id: opSpec.requiresEvent ? selectedEvent?.id ?? null : null,
      user_id: needsUserForOp ? selectedUser?.id ?? null : null,
      submission_id:
        opSpec.optionalSubmission && submissionId.trim().length > 0 ? submissionId.trim() : null,
    };

    setDispatching(true);
    try {
      const res = await dispatchAdminManualEmail(payload);
      setDispatchSuccess(formatDispatchSuccessMessage(res, t));
      onDispatched?.(res);
    } catch (err) {
      setDispatchError(getFriendlyErrorMessage(err));
    } finally {
      setDispatching(false);
    }
  };

  const buildPreviewPayload = (): EmailPreviewPayload => {
    const variant: EmailPreviewPayload['variant'] = {};
    if (previewSpec.hasDecisionVariant) {
      variant.decision = variantDecision;
    }
    if (previewSpec.hasFallbackVariant) {
      variant.fallback_source = variantFallbackSource;
    }
    if (previewSpec.hasLocationVariant) {
      variant.location_type = variantLocationType;
    }
    if (previewSpec.hasTopicVariant && variantTopicTitle.trim()) {
      variant.topic_title = variantTopicTitle.trim();
    }
    if (previewSpec.hasOutcomeVariant && variantOutcomeReason.trim()) {
      variant.outcome_reason = variantOutcomeReason.trim();
    }

    return {
      email_type: previewEmailType,
      event_id: previewEvent?.id ?? null,
      recipient_name: previewRecipientName.trim() || null,
      variant: Object.keys(variant).length > 0 ? variant : undefined,
    };
  };

  const handlePreview = async () => {
    setPreviewLoading(true);
    setPreviewError(null);
    try {
      const view = await previewAdminEmail(buildPreviewPayload());
      setPreviewResult(view);
    } catch (err) {
      setPreviewError(getFriendlyErrorMessage(err));
    } finally {
      setPreviewLoading(false);
    }
  };

  const handleSendTest = async () => {
    setTestSendError(null);
    setTestSendSuccess(null);

    const trimmedEmail = testToEmail.trim();
    if (trimmedEmail) {
      const msg = validateEmail(trimmedEmail);
      if (msg) {
        setTestEmailError(msg);
        testEmailRef.current?.focus();
        return;
      }
    }

    setTestSending(true);
    try {
      const res = await sendAdminTestEmail({
        ...buildPreviewPayload(),
        to_email: trimmedEmail || null,
      });
      setTestSendSuccess(
        t('admin.notifications.manual.testSentMsg', {
          email: res.to_email_masked,
          subject: res.subject,
        }),
      );
    } catch (err) {
      setTestSendError(getFriendlyErrorMessage(err));
    } finally {
      setTestSending(false);
    }
  };

  return (
    <Modal
      open
      size="lg"
      title={t('admin.notifications.manual.modalTitle')}
      onClose={onClose}
      footer={
        <>
          <Button type="button" variant="outline" onClick={onClose}>
            {t('common.close')}
          </Button>
          {activeMode === 'operational' ? (
            <Button
              type="submit"
              form={`${baseId}-op-form`}
              loading={dispatching}
            >
              <Send size={14} aria-hidden="true" />
              {t('admin.notifications.manual.sendOperationalBtn')}
            </Button>
          ) : null}
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <div
          className="tabs"
          role="tablist"
          aria-label={t('admin.notifications.manual.tabsAria')}
        >
          <button
            type="button"
            role="tab"
            aria-selected={activeMode === 'operational'}
            className={`tab-btn ${activeMode === 'operational' ? 'active' : ''}`}
            onClick={() => setActiveMode('operational')}
          >
            {t('admin.notifications.manual.tabOperational')}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={activeMode === 'preview'}
            className={`tab-btn ${activeMode === 'preview' ? 'active' : ''}`}
            onClick={() => setActiveMode('preview')}
          >
            {t('admin.notifications.manual.tabPreview')}
          </button>
        </div>

        {activeMode === 'operational' ? (
          <div role="tabpanel">
            <form
              id={`${baseId}-op-form`}
              className="flex flex-col gap-4"
              onSubmit={(e) => void handleOperationalSubmit(e)}
              noValidate
            >
              {dispatchSuccess ? (
                <Alert tone="success" title={t('admin.notifications.manual.queuedSuccessBannerTitle')}>
                  {dispatchSuccess}
                </Alert>
              ) : null}
              {dispatchError ? (
                <Alert tone="destructive" title={t('admin.notifications.manual.queuedErrBannerTitle')}>
                  {dispatchError}
                </Alert>
              ) : null}

              <SelectField
                id={`${baseId}-op-type`}
                label={t('admin.notifications.manual.opTypeFieldLabel')}
                required
                value={opEmailType}
                onChange={(e) => handleOpTypeChange(e.target.value as ManualEmailType)}
              >
                <EmailTypeOptgroups />
              </SelectField>

              <Alert tone="info" title={t('admin.notifications.manual.preconditionBannerTitle')}>
                {t(`admin.notifications.manual.catalog.${opSpec.value}.precondition`)}
              </Alert>

              {opSpec.supportsAudience ? (
                <div className="field">
                  <span className="field-label">{t('admin.notifications.manual.scopeFieldLabel')}</span>
                  <div className="flex flex-wrap gap-4 mt-1">
                    <label className="flex items-center gap-2 text-sm cursor-pointer">
                      <input
                        type="radio"
                        name={`${baseId}-scope`}
                        value="single_user"
                        checked={opScope === 'single_user'}
                        onChange={() => {
                          setOpScope('single_user');
                          setDispatchError(null);
                        }}
                      />
                      <span>{t('admin.notifications.manual.scopeSingle')}</span>
                    </label>
                    <label className="flex items-center gap-2 text-sm cursor-pointer">
                      <input
                        type="radio"
                        name={`${baseId}-scope`}
                        value="event_audience"
                        checked={opScope === 'event_audience'}
                        onChange={() => {
                          setOpScope('event_audience');
                          setOpUserError(null);
                          setDispatchError(null);
                        }}
                      />
                      <span>{t('admin.notifications.manual.scopeEventAll')}</span>
                    </label>
                  </div>
                </div>
              ) : null}

              {opSpec.requiresEvent ? (
                <SearchableEntityPicker
                  id={`${baseId}-op-event`}
                  label={t('admin.notifications.manual.targetEventLabel')}
                  searchPlaceholder={t('admin.notifications.manual.searchEventPlaceholder')}
                  emptyHint={t('admin.notifications.manual.noEventMatch')}
                  required
                  selected={selectedEvent}
                  error={opEventError ?? undefined}
                  inputRef={eventPickerInputRef}
                  onSelect={(ev) => {
                    setSelectedEvent(ev);
                    setOpEventError(null);
                    setDispatchError(null);
                  }}
                  fetchItems={fetchEvents}
                  renderTitle={(ev) => ev.title}
                  renderSubtitle={(ev) =>
                    ev.status
                      ? t('admin.notifications.manual.eventIdStatus', {
                          id: ev.id,
                          status: ev.status,
                        })
                      : t('admin.notifications.manual.eventIdOnly', { id: ev.id })
                  }
                />
              ) : null}

              {needsUserForOp ? (
                <SearchableEntityPicker
                  id={`${baseId}-op-user`}
                  label={t('admin.notifications.manual.targetUserLabel')}
                  searchPlaceholder={t('admin.notifications.manual.searchUserPlaceholder')}
                  emptyHint={t('admin.notifications.manual.noUserMatch')}
                  required
                  selected={selectedUser}
                  error={opUserError ?? undefined}
                  inputRef={userPickerInputRef}
                  onSelect={(u) => {
                    setSelectedUser(u);
                    setOpUserError(null);
                    setDispatchError(null);
                  }}
                  fetchItems={fetchUsers}
                  renderTitle={(u) => u.name}
                  renderSubtitle={(u) => `${u.email} • ID: ${u.id}`}
                />
              ) : null}

              {opSpec.optionalSubmission ? (
                <TextInput
                  id={`${baseId}-op-submission-id`}
                  label={t('admin.notifications.manual.submissionIdLabel')}
                  placeholder={t('admin.notifications.manual.submissionIdPlaceholder')}
                  hint={t('admin.notifications.manual.submissionIdHint')}
                  value={submissionId}
                  onChange={(e) => setSubmissionId(e.target.value)}
                />
              ) : null}
            </form>
          </div>
        ) : (
          <div role="tabpanel" className="flex flex-col gap-4">
            <Alert tone="info" title={t('admin.notifications.manual.previewSafeTitle')}>
              {t('admin.notifications.manual.previewSafeBefore')}
              <strong>{t('admin.notifications.manual.previewSafeTag')}</strong>
              {t('admin.notifications.manual.previewSafeAfter')}
            </Alert>

            <div className="filter-grid-compact">
              <SelectField
                id={`${baseId}-preview-type`}
                label={t('admin.notifications.manual.previewTypeLabel')}
                value={previewEmailType}
                onChange={(e) => {
                  setPreviewEmailType(e.target.value as ManualEmailType);
                  setPreviewError(null);
                  setTestSendError(null);
                }}
              >
                <EmailTypeOptgroups includePreviewOnly />
              </SelectField>

              <TextInput
                id={`${baseId}-preview-recipient-name`}
                label={t('admin.notifications.manual.previewRecipientNameLabel')}
                placeholder={t('admin.notifications.manual.previewRecipientPlaceholder')}
                value={previewRecipientName}
                onChange={(e) => setPreviewRecipientName(e.target.value)}
              />
            </div>

            {previewSpec.requiresEvent ? (
              <SearchableEntityPicker
                id={`${baseId}-preview-event`}
                label={t('admin.notifications.manual.previewEventContextLabel')}
                searchPlaceholder={t('admin.notifications.manual.previewEventSearchPlaceholder')}
                emptyHint={t('admin.notifications.manual.noEventMatch')}
                selected={previewEvent}
                onSelect={setPreviewEvent}
                fetchItems={fetchEvents}
                renderTitle={(ev) => ev.title}
                renderSubtitle={(ev) =>
                  ev.status
                    ? t('admin.notifications.manual.eventIdStatus', {
                        id: ev.id,
                        status: ev.status,
                      })
                    : t('admin.notifications.manual.eventIdOnly', { id: ev.id })
                }
              />
            ) : null}

            {previewSpec.hasDecisionVariant ||
            previewSpec.hasLocationVariant ||
            previewSpec.hasFallbackVariant ||
            previewSpec.hasTopicVariant ||
            previewSpec.hasOutcomeVariant ? (
              <Card compact>
                <div className="flex flex-col gap-3">
                  <span className="field-label m-0">
                    {t('admin.notifications.manual.variantSectionTitle')}
                  </span>
                  <div className="filter-grid-compact">
                    {previewSpec.hasDecisionVariant ? (
                      <SelectField
                        id={`${baseId}-var-decision`}
                        label={t('admin.notifications.manual.variantDecisionLabel')}
                        value={variantDecision}
                        onChange={(e) =>
                          setVariantDecision(e.target.value as 'approved' | 'rejected')
                        }
                      >
                        <option value="approved">{t('admin.notifications.manual.optApproved')}</option>
                        <option value="rejected">{t('admin.notifications.manual.optRejected')}</option>
                      </SelectField>
                    ) : null}

                    {previewSpec.hasLocationVariant ? (
                      <SelectField
                        id={`${baseId}-var-location`}
                        label={t('admin.notifications.manual.variantLocationLabel')}
                        value={variantLocationType}
                        onChange={(e) =>
                          setVariantLocationType(e.target.value as LocationType)
                        }
                      >
                        <option value="in_person">{t('admin.notifications.manual.optInPerson')}</option>
                        <option value="online">{t('admin.notifications.manual.optOnline')}</option>
                        <option value="hybrid">{t('admin.notifications.manual.optHybrid')}</option>
                      </SelectField>
                    ) : null}

                    {previewSpec.hasTopicVariant ? (
                      <TextInput
                        id={`${baseId}-var-topic`}
                        label={t('admin.notifications.manual.variantTopicLabel')}
                        value={variantTopicTitle}
                        onChange={(e) => setVariantTopicTitle(e.target.value)}
                      />
                    ) : null}

                    {previewSpec.hasOutcomeVariant ? (
                      <TextInput
                        id={`${baseId}-var-outcome`}
                        label={t('admin.notifications.manual.variantOutcomeLabel')}
                        value={variantOutcomeReason}
                        onChange={(e) => setVariantOutcomeReason(e.target.value)}
                      />
                    ) : null}
                  </div>

                  {previewSpec.hasFallbackVariant ? (
                    <label className="flex items-center gap-2 text-sm cursor-pointer">
                      <input
                        type="checkbox"
                        checked={variantFallbackSource}
                        onChange={(e) => setVariantFallbackSource(e.target.checked)}
                      />
                      <span>{t('admin.notifications.manual.variantFallbackCheckbox')}</span>
                    </label>
                  ) : null}
                </div>
              </Card>
            ) : null}

            <div className="flex items-center justify-between gap-3 flex-wrap">
              <Button
                type="button"
                variant="outline"
                loading={previewLoading}
                onClick={() => void handlePreview()}
              >
                <Eye size={14} aria-hidden="true" />
                {t('admin.notifications.manual.previewBtnExact')}
              </Button>
              {previewResult ? (
                <Badge tone="neutral">{previewResult.family}</Badge>
              ) : null}
            </div>

            {previewError ? (
              <Alert tone="destructive" title={t('admin.notifications.manual.previewErrTitle')}>
                {previewError}
              </Alert>
            ) : null}

            {previewResult ? (
              <div className="flex flex-col gap-3">
                <div>
                  <div className="field-label mb-1">
                    {t('admin.notifications.manual.subjectHeading')}
                  </div>
                  <pre className="code-preview-block">
                    <code>{previewResult.subject}</code>
                  </pre>
                </div>

                <div
                  className="tabs"
                  role="tablist"
                  aria-label={t('admin.notifications.manual.previewTabsAria')}
                >
                  <button
                    type="button"
                    role="tab"
                    aria-selected={previewTab === 'text'}
                    className={`tab-btn ${previewTab === 'text' ? 'active' : ''}`}
                    onClick={() => setPreviewTab('text')}
                  >
                    {t('admin.notifications.manual.tabTextLabel')}
                  </button>
                  <button
                    type="button"
                    role="tab"
                    aria-selected={previewTab === 'html'}
                    className={`tab-btn ${previewTab === 'html' ? 'active' : ''}`}
                    onClick={() => setPreviewTab('html')}
                  >
                    {t('admin.notifications.manual.tabHtmlLabel')}
                  </button>
                </div>

                <div role="tabpanel">
                  <pre className="code-preview-block">
                    <code>{previewTab === 'text' ? previewResult.text : previewResult.html}</code>
                  </pre>
                </div>
              </div>
            ) : null}

            <Card compact>
              <div className="flex flex-col gap-3">
                {testSendSuccess ? (
                  <Alert tone="success" title={t('admin.notifications.manual.testSentTitle')}>
                    {testSendSuccess}
                  </Alert>
                ) : null}
                {testSendError ? (
                  <Alert tone="destructive" title={t('admin.notifications.manual.testSentErrTitle')}>
                    {testSendError}
                  </Alert>
                ) : null}

                <div className="flex flex-wrap items-end gap-3">
                  <div className="flex-1">
                    <Field
                      id={`${baseId}-test-to-email`}
                      label={t('admin.notifications.manual.testEmailFieldLabel')}
                      hint={t('admin.notifications.manual.testEmailHint')}
                      error={testEmailError ?? undefined}
                    >
                      <input
                        ref={testEmailRef}
                        id={`${baseId}-test-to-email`}
                        type="email"
                        className={`input ${testEmailError ? 'input-error' : ''}`.trim()}
                        placeholder={t('admin.notifications.manual.testEmailPlaceholder')}
                        aria-invalid={Boolean(testEmailError) || undefined}
                        aria-describedby={
                          testEmailError
                            ? `${baseId}-test-to-email-error`
                            : `${baseId}-test-to-email-hint`
                        }
                        value={testToEmail}
                        onChange={(e) => {
                          setTestToEmail(e.target.value);
                          if (testEmailError) setTestEmailError(null);
                          if (testSendError) setTestSendError(null);
                        }}
                        onBlur={() => {
                          const trimmed = testToEmail.trim();
                          if (trimmed) {
                            setTestEmailError(validateEmail(trimmed));
                          }
                        }}
                      />
                    </Field>
                  </div>
                  <Button
                    type="button"
                    variant="primary"
                    loading={testSending}
                    onClick={() => void handleSendTest()}
                  >
                    <MailCheck size={14} aria-hidden="true" />
                    {t('admin.notifications.manual.sendTestBtnExact')}
                  </Button>
                </div>
              </div>
            </Card>
          </div>
        )}
      </div>
    </Modal>
  );
}

export function ManualEmailModal(props: ManualEmailModalProps) {
  if (!props.open) return null;
  const modalKey = `${props.initialUser?.id ?? 'none'}:${props.initialEvent?.id ?? 'none'}:${props.initialEmailType ?? 'auto'}`;
  return (
    <ManualEmailModalInner
      key={modalKey}
      onClose={props.onClose}
      onDispatched={props.onDispatched}
      initialUser={props.initialUser}
      initialEvent={props.initialEvent}
      initialEmailType={props.initialEmailType}
    />
  );
}

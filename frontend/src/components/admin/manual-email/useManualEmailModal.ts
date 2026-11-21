import { useId, useRef, useState, type FormEvent } from 'react';
import { useSafeAuthUser } from '../useSafeAuthUser';
import {
  apiFetch,
  dispatchAdminManualEmail,
  previewAdminEmail,
  sendAdminTestEmail,
} from '../../../lib/api';
import { getFriendlyErrorMessage } from '../../../lib/errors';
import { validateEmail } from '../../../lib/validation';
import type {
  AdminEventSummaryView,
  AdminUserView,
  EmailPreviewPayload,
  EmailPreviewView,
  ListResponse,
  LocationType,
  ManualDispatchPayload,
  ManualDispatchResponse,
  ManualEmailType,
} from '../../../types/api';
import { getSpec } from './catalog';
import type { ManualEmailEventSeed, ManualEmailModalProps, ManualEmailUserSeed } from '../ManualEmailModal';

function formatDispatchSuccessMessage(res: ManualDispatchResponse): string {
  if (res.kind === 'auth_queued') {
    const spec = getSpec(res.email_type as ManualEmailType);
    return `Đã xếp hàng gửi email ${spec.label} tới ${res.recipient_email_masked}.`;
  }
  if (res.kind === 'notification_queued') {
    return `Đã đưa email thông báo tới ${res.email.recipient_email} vào hàng đợi gửi (trạng thái: ${res.email.status}).`;
  }
  return `Đã kích hoạt hàng đợi gửi cho toàn bộ đối tượng sự kiện (Outbox: ${res.outbox_status}).`;
}

export function useManualEmailModal({
  onDispatched,
  initialUser = null,
  initialEvent = null,
  initialEmailType,
}: Omit<ManualEmailModalProps, 'open' | 'onClose'>) {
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
  const [operationalConfirmOpen, setOperationalConfirmOpen] = useState(false);
  const [pendingOperationalPayload, setPendingOperationalPayload] = useState<ManualDispatchPayload | null>(null);

  const userPickerInputRef = useRef<HTMLInputElement | null>(null);
  const eventPickerInputRef = useRef<HTMLInputElement | null>(null);

  // --- Tab 2: Preview & Test-send state ---
  const [previewEmailType, setPreviewEmailType] = useState<ManualEmailType>(defaultEmailType);
  const [previewRecipientName, setPreviewRecipientName] = useState(
    () => initialUser?.name ?? 'Nguyễn Văn An',
  );
  const [previewEvent, setPreviewEvent] = useState<ManualEmailEventSeed | null>(initialEvent);
  const [variantDecision, setVariantDecision] = useState<'approved' | 'rejected'>('approved');
  const [variantFallbackSource, setVariantFallbackSource] = useState(false);
  const [variantLocationType, setVariantLocationType] = useState<LocationType>('hybrid');
  const [variantTopicTitle, setVariantTopicTitle] = useState(
    'Kiến trúc Rust bất đồng bộ với Tokio',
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
  const [testConfirmOpen, setTestConfirmOpen] = useState(false);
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
      setOpEventError('Vui lòng chọn sự kiện cho loại email này.');
      firstInvalid = 'event';
    }
    if (needsUserForOp && !selectedUser) {
      setOpUserError('Vui lòng chọn người dùng nhận email.');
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

    setPendingOperationalPayload(payload);
    setOperationalConfirmOpen(true);
  };

  const confirmOperationalSend = async () => {
    if (!pendingOperationalPayload) return;
    setDispatching(true);
    setDispatchError(null);
    try {
      const res = await dispatchAdminManualEmail(pendingOperationalPayload);
      setDispatchSuccess(formatDispatchSuccessMessage(res));
      setOperationalConfirmOpen(false);
      setPendingOperationalPayload(null);
      onDispatched?.(res);
    } catch (err) {
      setDispatchError(getFriendlyErrorMessage(err));
    } finally {
      setDispatching(false);
    }
  };

  const closeOperationalConfirm = () => {
    if (dispatching) return;
    setOperationalConfirmOpen(false);
    setPendingOperationalPayload(null);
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

    setTestConfirmOpen(true);
  };

  const confirmTestSend = async () => {
    const trimmedEmail = testToEmail.trim();
    setTestSending(true);
    try {
      const res = await sendAdminTestEmail({
        ...buildPreviewPayload(),
        to_email: trimmedEmail || null,
      });
      setTestSendSuccess(
        `Đã gửi email thử nghiệm [THỬ NGHIỆM] tới ${res.to_email_masked}. Tiêu đề: ${res.subject}`,
      );
      setTestConfirmOpen(false);
    } catch (err) {
      setTestSendError(getFriendlyErrorMessage(err));
    } finally {
      setTestSending(false);
    }
  };

  const controller = {
    baseId, activeMode, setActiveMode, opEmailType, opScope, setOpScope, selectedUser, setSelectedUser,
    selectedEvent, setSelectedEvent, submissionId, setSubmissionId, opUserError, setOpUserError,
    opEventError, setOpEventError, dispatching, dispatchError, setDispatchError, dispatchSuccess,
    operationalConfirmOpen, pendingOperationalPayload, closeOperationalConfirm, confirmOperationalSend,
    previewEmailType, setPreviewEmailType, previewRecipientName, setPreviewRecipientName, previewEvent,
    setPreviewEvent, variantDecision, setVariantDecision, variantFallbackSource, setVariantFallbackSource,
    variantLocationType, setVariantLocationType, variantTopicTitle, setVariantTopicTitle,
    variantOutcomeReason, setVariantOutcomeReason, previewTab, setPreviewTab, previewResult,
    previewLoading, previewError, setPreviewError, testToEmail, setTestToEmail, testEmailError,
    setTestEmailError, testSending, testSendSuccess, testSendError, setTestSendError, testConfirmOpen,
    setTestConfirmOpen, confirmTestSend, opSpec,
    previewSpec, needsUserForOp, fetchUsers, fetchEvents, handleOpTypeChange, handleOperationalSubmit,
    handlePreview, handleSendTest,
  };
  return [controller, userPickerInputRef, eventPickerInputRef, testEmailRef] as const;
}

export type ManualEmailModalController = ReturnType<typeof useManualEmailModal>[0];

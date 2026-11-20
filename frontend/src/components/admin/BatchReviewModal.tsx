import { useState, type FormEvent } from 'react';
import { Check, X } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import { ApiError, batchReviewAdminRegistrations } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { countChars } from '../../lib/validation';
import type { BatchReviewDecision, BatchReviewRegistrationsView } from '../../types/api';

export interface BatchReviewModalProps {
  open: boolean;
  decision: BatchReviewDecision;
  eventId: string;
  eventTitle: string;
  registrationIds: string[];
  generalSelectedCount?: number;
  extraSlotSelectedCount?: number;
  capacity?: number | null;
  generalRegisteredCount?: number | null;
  onClose: () => void;
  onSuccess: (result: BatchReviewRegistrationsView) => void;
  onConflictRefresh?: () => void;
}

const REVIEW_NOTE_MAX = 1000;

function BatchReviewModalInner({
  decision,
  eventId,
  eventTitle,
  registrationIds,
  generalSelectedCount,
  extraSlotSelectedCount = 0,
  capacity,
  generalRegisteredCount,
  onClose,
  onSuccess,
  onConflictRefresh,
}: Omit<BatchReviewModalProps, 'open'>) {
  const [reviewNote, setReviewNote] = useState('');
  const [noteError, setNoteError] = useState<string | null>(null);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const isApprove = decision === 'approve';
  const totalSelected = registrationIds.length;
  const generalNeeded = generalSelectedCount ?? totalSelected;
  const hasCapacityInfo =
    typeof capacity === 'number' &&
    capacity > 0 &&
    typeof generalRegisteredCount === 'number' &&
    generalRegisteredCount >= 0;
  const projectedGeneral = hasCapacityInfo ? generalRegisteredCount + generalNeeded : 0;
  const overCapacity = hasCapacityInfo && projectedGeneral > capacity;
  const remainingAfter = hasCapacityInfo ? Math.max(0, capacity - projectedGeneral) : 0;

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setSubmitError(null);
    setNoteError(null);

    if (reviewNote.includes('\0')) {
      setNoteError('Ghi chú chứa ký tự không hợp lệ.');
      document.getElementById('batch-review-note')?.focus();
      return;
    }

    const trimmed = reviewNote.trim();
    const len = countChars(trimmed);
    if (!isApprove && len === 0) {
      setNoteError('Vui lòng nhập lý do từ chối chung (từ 1 đến 1000 ký tự).');
      document.getElementById('batch-review-note')?.focus();
      return;
    }
    if (len > REVIEW_NOTE_MAX) {
      setNoteError(`Ghi chú không được vượt quá ${REVIEW_NOTE_MAX} ký tự.`);
      document.getElementById('batch-review-note')?.focus();
      return;
    }

    setSubmitting(true);
    try {
      const res = await batchReviewAdminRegistrations(eventId, {
        decision,
        registration_ids: registrationIds,
        ...(trimmed ? { review_note: trimmed } : {}),
      });
      onSuccess(res);
    } catch (err) {
      const fieldErrors = extractFieldErrors(err);
      if (fieldErrors.review_note) {
        setNoteError(fieldErrors.review_note);
      }
      setSubmitError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        onConflictRefresh?.();
      }
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open
      title={isApprove ? `Duyệt hàng loạt (${totalSelected} đơn)` : `Từ chối hàng loạt (${totalSelected} đơn)`}
      onClose={() => !submitting && onClose()}
      footer={
        <>
          <Button variant="secondary" disabled={submitting} onClick={onClose}>
            Hủy
          </Button>
          <Button
            type="submit"
            form="batch-review-form"
            variant={isApprove ? 'primary' : 'destructive'}
            loading={submitting}
          >
            {isApprove ? <Check size={14} aria-hidden="true" /> : <X size={14} aria-hidden="true" />}
            {isApprove ? `Xác nhận duyệt ${totalSelected} đơn` : `Xác nhận từ chối ${totalSelected} đơn`}
          </Button>
        </>
      }
    >
      <form id="batch-review-form" className="form-stack" onSubmit={handleSubmit} noValidate>
        {submitError ? <Alert tone="destructive">{submitError}</Alert> : null}

        <div className="batch-review-summary">
          <div className="text-sm">
            <strong>Sự kiện:</strong> {eventTitle}
          </div>
          <div className="text-sm text-muted">
            Số đơn đã chọn: <strong className="tabular-nums">{totalSelected}</strong>
            {extraSlotSelectedCount > 0 ? (
              <span>
                {' '}
                (gồm <strong className="tabular-nums">{generalNeeded}</strong> suất chung và{' '}
                <strong className="tabular-nums">{extraSlotSelectedCount}</strong> suất bổ sung)
              </span>
            ) : null}
          </div>

          {isApprove && hasCapacityInfo ? (
            <>
              <div className="text-xs text-muted tabular-nums">
                Sức chứa suất chung dự kiến: {generalRegisteredCount} + {generalNeeded} ={' '}
                <strong>
                  {projectedGeneral} / {capacity}
                </strong>{' '}
                (còn lại {remainingAfter} chỗ)
              </div>
              <progress
                className={overCapacity ? 'batch-capacity-meter is-over' : 'batch-capacity-meter'}
                max={capacity}
                value={Math.min(projectedGeneral, capacity)}
                aria-label="Dự báo sức chứa sau khi duyệt hàng loạt"
              />
            </>
          ) : null}
        </div>

        {isApprove && overCapacity ? (
          <Alert tone="warning">
            Nhóm đã chọn cần {generalNeeded} chỗ chung nhưng chỉ còn {Math.max(0, capacity - generalRegisteredCount)} chỗ trống. Giao dịch sẽ bị từ chối toàn phần nếu bạn tiếp tục.
          </Alert>
        ) : null}

        {!isApprove ? (
          <Alert tone="info">
            Các đơn dùng suất chung bị từ chối sẽ được xử lý trong một giao dịch nguyên tử; nếu sự kiện đang mở và còn chỗ trống, hệ thống sẽ tự động đôn danh sách chờ theo thứ tự FIFO trong một lượt.
          </Alert>
        ) : null}

        <TextareaField
          id="batch-review-note"
          name="review_note"
          label={isApprove ? 'Ghi chú duyệt (tùy chọn)' : 'Lý do từ chối chung'}
          required={!isApprove}
          maxLength={REVIEW_NOTE_MAX}
          autoFocus={!isApprove}
          disabled={submitting}
          value={reviewNote}
          onChange={(e) => {
            setReviewNote(e.target.value);
            if (noteError) {
              setNoteError(null);
            }
          }}
          error={noteError ?? undefined}
          hint={
            isApprove
              ? 'Ghi chú này (nếu nhập) sẽ lưu vào tất cả đơn vừa duyệt.'
              : 'Lý do này sẽ hiển thị cho toàn bộ ứng viên trong nhóm bị từ chối.'
          }
        />
      </form>
    </Modal>
  );
}

export function BatchReviewModal({ open, ...props }: BatchReviewModalProps) {
  if (!open || props.registrationIds.length === 0) return null;
  const resetKey = `${props.decision}-${props.eventId}-${props.registrationIds.join(',')}`;
  return <BatchReviewModalInner key={resetKey} {...props} />;
}

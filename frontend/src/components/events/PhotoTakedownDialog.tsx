import { useId, useRef, useState, type FormEvent } from 'react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import { createPhotoTakedownRequest } from '../../lib/eventPhotosApi';
import { getFriendlyErrorMessage } from '../../lib/errors';
import type { EventPhotoItemView, PhotoTakedownRequestView } from '../../types/api';

const REASON_MIN_LENGTH = 10;
const REASON_MAX_LENGTH = 500;

export interface PhotoTakedownDialogProps {
  eventId: string;
  eventTitle: string;
  photo: EventPhotoItemView | null;
  onClose: () => void;
  onSubmitted: (created: PhotoTakedownRequestView) => void;
}

function validateTakedownReason(raw: string): string | undefined {
  const len = Array.from(raw.trim()).length;
  if (len === 0) {
    return 'Enter why you would like this photo removed.';
  }
  if (len < REASON_MIN_LENGTH) {
    return `Enter at least ${REASON_MIN_LENGTH} characters so organizers understand your request.`;
  }
  if (len > REASON_MAX_LENGTH) {
    return `Keep the reason within ${REASON_MAX_LENGTH} characters.`;
  }
  return undefined;
}

export function PhotoTakedownDialog(props: PhotoTakedownDialogProps) {
  return <PhotoTakedownDialogInner key={props.photo?.id ?? 'closed'} {...props} />;
}

function PhotoTakedownDialogInner({
  eventId,
  eventTitle,
  photo,
  onClose,
  onSubmitted,
}: PhotoTakedownDialogProps) {
  const formId = useId();
  const fieldId = `${formId}-reason`;
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const [reason, setReason] = useState('');
  const [touched, setTouched] = useState(false);
  const [fieldError, setFieldError] = useState<string | undefined>(undefined);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const charCount = Array.from(reason.trim()).length;

  const handleClose = () => {
    if (!submitting) {
      onClose();
    }
  };

  const handleBlur = () => {
    setTouched(true);
    setFieldError(validateTakedownReason(reason));
  };

  const handleChange = (next: string) => {
    setReason(next);
    if (submitError) {
      setSubmitError(null);
    }
    if (touched || fieldError) {
      const nextErr = validateTakedownReason(next);
      if (!nextErr) {
        setFieldError(undefined);
      } else if (touched) {
        setFieldError(nextErr);
      }
    }
  };

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (!photo || submitting) return;

    setTouched(true);
    const err = validateTakedownReason(reason);
    if (err) {
      setFieldError(err);
      textareaRef.current?.focus();
      return;
    }

    setFieldError(undefined);
    setSubmitError(null);
    setSubmitting(true);
    try {
      const created = await createPhotoTakedownRequest(eventId, photo.id, reason.trim());
      onSubmitted(created);
    } catch (apiErr) {
      setSubmitError(getFriendlyErrorMessage(apiErr));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={photo !== null}
      size="sm"
      title="Request photo removal"
      onClose={handleClose}
      footer={
        <>
          <Button type="button" variant="secondary" onClick={handleClose} disabled={submitting}>
            Cancel
          </Button>
          <Button
            type="submit"
            form={formId}
            variant="destructive"
            loading={submitting}
          >
            Submit request
          </Button>
        </>
      }
    >
      {photo ? (
        <form id={formId} noValidate onSubmit={handleSubmit} className="ui-flex ui-flex-col ui-gap-4">
          <div className="ui-flex ui-items-center ui-gap-3 rounded-sm border border-solid border-border-hairline bg-surface-muted p-2.5">
            <img
              src={photo.thumb_url}
              alt={photo.alt_text || photo.caption || `${eventTitle} photo thumbnail`}
              width={photo.thumb_width}
              height={photo.thumb_height}
              decoding="async"
              className="aspect-[4/3] w-20 shrink-0 rounded-sm object-cover bg-surface-hover"
            />
            <div className="min-w-0 ui-flex-1">
              <p className="ui-m-0 ui-text-xs ui-font-medium text-text-strong">
                {photo.caption || 'Selected event photo'}
              </p>
              <p className="ui-m-0 mt-1 ui-text-xs text-text-muted">
                Organizers review removal requests and immediately hide approved photos from the gallery.
              </p>
            </div>
          </div>

          {submitError ? <Alert tone="destructive">{submitError}</Alert> : null}

          <TextareaField
            ref={textareaRef}
            id={fieldId}
            label="Reason for removal"
            required
            rows={4}
            maxLength={REASON_MAX_LENGTH}
            value={reason}
            error={fieldError}
            persistentHint
            hint={`${charCount}/${REASON_MAX_LENGTH} characters (minimum ${REASON_MIN_LENGTH}).`}
            placeholder="Describe why you would like this photo removed (for example, privacy preference or incorrect context)."
            onChange={(e) => handleChange(e.target.value)}
            onBlur={handleBlur}
          />
        </form>
      ) : null}
    </Modal>
  );
}

import { useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import { NativeSelect } from '../ui/NativeSelect';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { submitResourceReport } from '../../lib/resourcesApi';
import type { ResourceLibraryItemView, ResourceReportReason } from '../../types/api';

const REASON_OPTIONS: Array<{ value: ResourceReportReason; label: string }> = [
  { value: 'broken_link', label: 'Broken or dead link' },
  { value: 'outdated', label: 'Outdated guidance or AWS console change' },
  { value: 'wrong_metadata', label: 'Incorrect event, speaker, or tags' },
  { value: 'inappropriate', label: 'Inappropriate or off-topic content' },
];

export interface ReportResourceDialogProps {
  target: ResourceLibraryItemView | null;
  isAuthenticated: boolean;
  loginNextHref: string;
  onClose: () => void;
  onSubmitted: (target: ResourceLibraryItemView, reason: ResourceReportReason) => void;
}

export function ReportResourceDialog({
  target,
  isAuthenticated,
  loginNextHref,
  onClose,
  onSubmitted,
}: ReportResourceDialogProps) {
  const [submitting, setSubmitting] = useState(false);

  return (
    <Modal
      open={Boolean(target)}
      title="Report resource issue"
      size="sm"
      onClose={() => {
        if (!submitting) onClose();
      }}
    >
      {!target ? null : !isAuthenticated ? (
        <div className="ui-flex flex-col gap-4">
          <p className="ui-m-0 text-sm text-text-muted">
            Sign in with a verified account to report broken links or outdated content for{' '}
            <strong className="text-text-strong">{target.title}</strong>.
          </p>
          <div className="ui-flex flex-wrap justify-end gap-2">
            <Button type="button" variant="secondary" onClick={onClose}>
              Cancel
            </Button>
            <Button asChild variant="primary">
              <Link to={loginNextHref}>Sign in to report</Link>
            </Button>
          </div>
        </div>
      ) : (
        <ReportResourceForm
          key={`${target.source_kind}:${target.id}`}
          target={target}
          submitting={submitting}
          setSubmitting={setSubmitting}
          onClose={onClose}
          onSubmitted={onSubmitted}
        />
      )}
    </Modal>
  );
}

function ReportResourceForm({
  target,
  submitting,
  setSubmitting,
  onClose,
  onSubmitted,
}: {
  target: ResourceLibraryItemView;
  submitting: boolean;
  setSubmitting: (value: boolean) => void;
  onClose: () => void;
  onSubmitted: (target: ResourceLibraryItemView, reason: ResourceReportReason) => void;
}) {
  const [reason, setReason] = useState<ResourceReportReason>('broken_link');
  const [details, setDetails] = useState('');
  const [error, setError] = useState<string | null>(null);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (submitting) return;
    if (details.includes('\0')) {
      setError('Details contain an invalid character.');
      return;
    }
    const cleanDetails = details.trim();
    if (cleanDetails.length > 500) {
      setError('Details must not exceed 500 characters.');
      return;
    }

    setSubmitting(true);
    setError(null);
    try {
      await submitResourceReport({
        source_kind: target.source_kind,
        target_pid: target.id,
        reason,
        details: cleanDetails || undefined,
      });
      onSubmitted(target, reason);
      onClose();
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <form className="ui-flex flex-col gap-4" onSubmit={(e) => void handleSubmit(e)}>
          <p className="ui-m-0 text-sm text-text-muted">
            Flag an issue with <strong className="text-text-strong">{target.title}</strong> for organizer review.
          </p>

          {error ? <Alert tone="destructive">{error}</Alert> : null}

          <div className="ui-flex flex-col gap-1.5">
            <label htmlFor="resource-report-reason" className="text-sm font-medium text-text-strong">
              Reason
            </label>
            <NativeSelect
              id="resource-report-reason"
              value={reason}
              disabled={submitting}
              onChange={(e) => setReason(e.target.value as ResourceReportReason)}
            >
              {REASON_OPTIONS.map((opt) => (
                <option key={opt.value} value={opt.value}>
                  {opt.label}
                </option>
              ))}
            </NativeSelect>
          </div>

          <TextareaField
            id="resource-report-details"
            label="Additional details (optional)"
            maxLength={500}
            rows={3}
            disabled={submitting}
            placeholder="Share what changed or where the link points..."
            value={details}
            onChange={(e) => setDetails(e.target.value)}
          />

          <div className="ui-flex flex-wrap justify-end gap-2">
            <Button type="button" variant="secondary" disabled={submitting} onClick={onClose}>
              Cancel
            </Button>
            <Button type="submit" variant="primary" loading={submitting} disabled={submitting}>
              Submit report
            </Button>
          </div>
        </form>
  );
}

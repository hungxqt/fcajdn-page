import { Button } from '../../../components/ui/Button';
import { Alert } from '../../../components/ui/Alert';
import { Modal } from '../../../components/ui/Modal';
import { TextareaField } from '../../../components/ui/FormFields';
import type { SubmissionDetailController } from './useSubmissionDetailPage';

export function SubmissionRevokeDialog({ controller: c }: { controller: SubmissionDetailController; }) {
  const { revokeOpen, revoking, setRevokeOpen, handleRevokeSubmission, revokeNote, setRevokeNote,
    revokeNoteError, setRevokeNoteError } = c;
  return (
    <>
    <Modal
      open={revokeOpen}
      title="Revoke talk"
      onClose={() => !revoking && setRevokeOpen(false)}
      footer={
        <>
          <Button
            variant="secondary"
            disabled={revoking}
            onClick={() => setRevokeOpen(false)}
          >
            Cancel
          </Button>
          <Button
            type="submit"
            form="revoke-submission-form"
            variant="destructive"
            loading={revoking}
          >
            Confirm revoke talk
          </Button>
        </>
      }
    >
      <form
        id="revoke-submission-form"
        className="form-stack"
        onSubmit={handleRevokeSubmission}
        noValidate
      >
        <Alert tone="warning">
          After revoking, the talk leaves the public agenda, the event's approved speaker count
          drops by 1, and the speaker's check-in ticket for this talk is no longer valid.
        </Alert>
        <TextareaField
          id="revoke-submission-note"
          label="Reason for revoking talk"
          required
          autoFocus
          rows={4}
          placeholder="Enter the reason for revoking (1 to 1000 characters)..."
          disabled={revoking}
          value={revokeNote}
          onChange={(e) => {
            setRevokeNote(e.target.value);
            if (revokeNoteError) setRevokeNoteError(null);
          }}
          error={revokeNoteError ?? undefined}
          hint="Required, 1 to 1000 characters. The speaker sees this reason in their proposal details."
        />
      </form>
    </Modal>
    </>
  );
}

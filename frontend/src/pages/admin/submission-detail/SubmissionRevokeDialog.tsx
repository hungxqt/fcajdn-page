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
      title="Thu hồi bài trình bày"
      onClose={() => !revoking && setRevokeOpen(false)}
      footer={
        <>
          <Button
            variant="secondary"
            disabled={revoking}
            onClick={() => setRevokeOpen(false)}
          >
            Hủy
          </Button>
          <Button
            type="submit"
            form="revoke-submission-form"
            variant="destructive"
            loading={revoking}
          >
            Xác nhận thu hồi bài trình bày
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
          Sau khi thu hồi: bài trình bày sẽ rời khỏi chương trình công khai, số diễn giả đã duyệt
          của sự kiện giảm đi 1, và vé check-in của diễn giả cho bài nói này sẽ không còn hợp lệ.
        </Alert>
        <TextareaField
          id="revoke-submission-note"
          label="Lý do thu hồi bài trình bày"
          required
          autoFocus
          rows={4}
          placeholder="Nhập lý do thu hồi (từ 1 đến 1000 ký tự)..."
          disabled={revoking}
          value={revokeNote}
          onChange={(e) => {
            setRevokeNote(e.target.value);
            if (revokeNoteError) setRevokeNoteError(null);
          }}
          error={revokeNoteError ?? undefined}
          hint="Bắt buộc từ 1 đến 1000 ký tự. Diễn giả sẽ thấy lý do này trong chi tiết đề xuất của họ."
        />
      </form>
    </Modal>
    </>
  );
}

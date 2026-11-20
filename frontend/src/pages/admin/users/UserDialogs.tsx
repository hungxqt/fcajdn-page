import { Link } from 'react-router-dom';
import { Alert } from '../../../components/ui/Alert';
import { Badge } from '../../../components/ui/Card';
import { Button } from '../../../components/ui/Button';
import { Modal } from '../../../components/ui/Modal';
import { TextareaField } from '../../../components/ui/FormFields';
import { UserAvatar } from '../../../components/ui/UserAvatar';
import { VerifyAccountModal } from '../../../components/admin/VerifyAccountModal';
import { formatEventDateTime } from '../../../lib/format';
import { isAccountVerified } from '../../../lib/accountVerification';
import type { AdminUsersModel } from './useAdminUsers';

export function UserDialogs({ model }: { model: AdminUsersModel }) {
  const { selectedUser, setSelectedUser, actionBusy, handleSuspend, handleReactivate,
    suspendReason, setSuspendReason, suspendErr, verifyTarget, verifyReason, setVerifyReason,
    verifyReasonErr, setVerifyReasonErr, verifySubmitErr, verifyBusy, closeVerifyModal,
    handleConfirmVerify } = model;
  return (
<>
      <Modal
        open={Boolean(selectedUser)}
        title={selectedUser ? `Tài khoản: ${selectedUser.name}` : 'Chi tiết tài khoản'}
        onClose={() => !actionBusy && setSelectedUser(null)}
        footer={
          selectedUser ? (
            <>
              <Link
                to={`/admin/users/${encodeURIComponent(selectedUser.id)}`}
                className="btn btn-outline btn-sm"
              >
                Trang hồ sơ đầy đủ
              </Link>
              <Button
                variant="secondary"
                onClick={() => setSelectedUser(null)}
                disabled={actionBusy}
              >
                Đóng
              </Button>
              {selectedUser.status === 'active' ? (
                <Button variant="destructive" loading={actionBusy} onClick={handleSuspend}>
                  Khóa tài khoản
                </Button>
              ) : selectedUser.status === 'suspended' ? (
                <Button loading={actionBusy} onClick={handleReactivate}>
                  Mở khóa tài khoản
                </Button>
              ) : null}
            </>
          ) : null
        }
      >
        {selectedUser ? (
          <div className="flex flex-col gap-3">
            <div className="flex items-center gap-3">
              <UserAvatar
                avatar={selectedUser.avatar ?? null}
                name={selectedUser.name}
                size={40}
                userId={selectedUser.id}
                decorative
              />
              <div>
                <div className="text-sm font-semibold">{selectedUser.name}</div>
                <div className="text-xs text-muted">{selectedUser.email}</div>
              </div>
            </div>
            <div className="text-sm flex flex-wrap items-center gap-2">
              <strong>Vai trò:</strong>
              <Badge tone={selectedUser.role === 'admin' ? 'ink' : 'neutral'}>
                {selectedUser.role === 'admin' ? 'Admin' : 'User'}
              </Badge>
              <Badge tone={isAccountVerified(selectedUser) ? 'ink' : 'neutral'}>
                {isAccountVerified(selectedUser) ? 'Đã xác minh' : 'Chưa xác minh'}
              </Badge>
            </div>
            <div className="text-sm tabular-nums">
              <strong>Lượt đăng ký tham dự:</strong> {selectedUser.registration_count}
              {selectedUser.pending_application_count !== undefined
                ? ` · Đơn chờ duyệt: ${selectedUser.pending_application_count}`
                : ''}
              {selectedUser.speaker_submission_count !== undefined
                ? ` · Đề xuất diễn giả: ${selectedUser.speaker_submission_count}`
                : ''}
            </div>
            {selectedUser.status === 'deactivated' ? (
              <Alert tone="info">
                Tài khoản đã được chủ sở hữu tự đóng vĩnh viễn
                {selectedUser.deactivated_at
                  ? ` lúc ${formatEventDateTime(selectedUser.deactivated_at)}`
                  : ''}
                {selectedUser.status_reason ? ` (lý do: ${selectedUser.status_reason})` : ''}.
              </Alert>
            ) : selectedUser.status === 'suspended' ? (
              <Alert tone="destructive">
                Đã bị khóa{selectedUser.status_reason ? `: ${selectedUser.status_reason}` : '.'}
              </Alert>
            ) : (
              <TextareaField
                id="suspend-reason"
                label="Lý do tạm khóa tài khoản"
                required
                placeholder="Nhập lý do khóa tài khoản..."
                value={suspendReason}
                onChange={(e) => setSuspendReason(e.target.value)}
                error={suspendErr ?? undefined}
              />
            )}
          </div>
        ) : null}
      </Modal>

      <VerifyAccountModal
        open={Boolean(verifyTarget)}
        target={verifyTarget}
        reason={verifyReason}
        reasonError={verifyReasonErr}
        submitError={verifySubmitErr}
        submitting={verifyBusy}
        onReasonChange={(value) => {
          setVerifyReason(value);
          if (verifyReasonErr) setVerifyReasonErr(null);
        }}
        onClose={closeVerifyModal}
        onConfirm={() => void handleConfirmVerify()}
      />
</>
  );
}

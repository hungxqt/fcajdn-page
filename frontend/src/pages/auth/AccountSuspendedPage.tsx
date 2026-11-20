import { Link, useLocation } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { Alert } from '../../components/ui/Alert';
import { useAuth } from '../../context/AuthContext';
import { useDocumentTitle } from '../../lib/useDocumentTitle';

export function AccountSuspendedPage() {
  const { suspendedReason, deactivatedReason, clearSuspendedFlag, clearDeactivatedFlag } =
    useAuth();
  const location = useLocation();
  const navState = location.state as {
    accountDeactivated?: boolean;
    status?: string;
    reason?: string;
  } | null;

  const isDeactivated = Boolean(
    deactivatedReason || navState?.accountDeactivated || navState?.status === 'deactivated',
  );

  useDocumentTitle(isDeactivated ? 'Tài khoản đã được đóng' : 'Tài khoản tạm khóa');

  const handleClearFlags = () => {
    clearSuspendedFlag();
    clearDeactivatedFlag?.();
  };

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title" style={{ fontSize: 24 }}>
          {isDeactivated ? 'Tài khoản đã được đóng' : 'Tài khoản tạm khóa'}
        </h1>
        <Alert tone="destructive" className="mt-4">
          {isDeactivated
            ? deactivatedReason ||
              navState?.reason ||
              'Tài khoản này đã được đóng vĩnh viễn và không thể đăng nhập hoặc thực hiện thao tác.'
            : suspendedReason ||
              'Tài khoản của bạn hiện đang bị tạm khóa và không thể đăng nhập hoặc thực hiện thao tác.'}
        </Alert>
        <p className="text-sm text-muted mt-4">
          {isDeactivated
            ? 'Việc đóng tài khoản là vĩnh viễn và không thể tự khôi phục. Bạn vẫn có thể xem các sự kiện công khai hoặc đăng nhập bằng tài khoản khác.'
            : 'Nếu bạn cho rằng đây là nhầm lẫn, vui lòng liên hệ quản trị viên nền tảng để được hỗ trợ khôi phục.'}
        </p>
        <div className="flex items-center gap-2 mt-6">
          <Link to="/events" className="btn btn-primary" onClick={handleClearFlags}>
            Xem sự kiện công khai
          </Link>
          <Link to="/login" className="btn btn-secondary" onClick={handleClearFlags}>
            Thử tài khoản khác
          </Link>
        </div>
      </Card>
    </div>
  );
}

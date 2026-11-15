import { Link } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { Alert } from '../../components/ui/Alert';
import { useAuth } from '../../context/AuthContext';

export function AccountSuspendedPage() {
  const { suspendedReason, clearSuspendedFlag } = useAuth();

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title" style={{ fontSize: 24 }}>
          Tài khoản tạm khóa
        </h1>
        <Alert tone="destructive" className="mt-4">
          {suspendedReason || 'Tài khoản của bạn hiện đang bị tạm khóa và không thể đăng nhập hoặc thực hiện thao tác.'}
        </Alert>
        <p className="text-sm text-muted mt-4">
          Nếu bạn cho rằng đây là nhầm lẫn, vui lòng liên hệ quản trị viên nền tảng để được hỗ trợ khôi phục.
        </p>
        <div className="flex items-center gap-2 mt-6">
          <Link to="/events" className="btn btn-primary" onClick={clearSuspendedFlag}>
            Xem sự kiện công khai
          </Link>
          <Link to="/login" className="btn btn-secondary" onClick={clearSuspendedFlag}>
            Thử tài khoản khác
          </Link>
        </div>
      </Card>
    </div>
  );
}

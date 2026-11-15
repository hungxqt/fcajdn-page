import type { ReactNode } from 'react';
import { Link, Navigate, useLocation } from 'react-router-dom';
import { useAuth } from '../../context/AuthContext';
import { LoadingState } from '../ui/Feedback';
import { Card } from '../ui/Card';
import { Alert } from '../ui/Alert';

export function RequireAuth({ children }: { children: ReactNode }) {
  const { user, loading, suspendedReason } = useAuth();
  const location = useLocation();

  if (loading) {
    return <LoadingState label="Đang kiểm tra phiên đăng nhập..." />;
  }

  if (suspendedReason) {
    return <Navigate to="/account-suspended" replace />;
  }

  if (!user) {
    const redirect = `${location.pathname}${location.search}`;
    return <Navigate to="/login" state={{ from: redirect }} replace />;
  }

  return <>{children}</>;
}

export function RequireAdmin({ children }: { children: ReactNode }) {
  const { user, loading, isAdmin, suspendedReason } = useAuth();
  const location = useLocation();

  if (loading) {
    return <LoadingState label="Đang kiểm tra quyền truy cập..." />;
  }

  if (suspendedReason) {
    return <Navigate to="/account-suspended" replace />;
  }

  if (!user) {
    const redirect = `${location.pathname}${location.search}`;
    return <Navigate to="/login" state={{ from: redirect }} replace />;
  }

  if (!isAdmin) {
    return (
      <Card>
        <Alert tone="destructive" title="Không có quyền truy cập">
          Trang quản trị chỉ dành cho tài khoản Quản trị viên (Admin).
        </Alert>
        <div className="mt-4">
          <Link to="/events" className="btn btn-primary">
            Quay lại trang Sự kiện
          </Link>
        </div>
      </Card>
    );
  }

  return <>{children}</>;
}

export function GuestOnly({ children }: { children: ReactNode }) {
  const { user, loading } = useAuth();

  if (loading) {
    return <LoadingState label="Đang tải..." />;
  }

  if (user) {
    return <Navigate to="/events" replace />;
  }

  return <>{children}</>;
}
